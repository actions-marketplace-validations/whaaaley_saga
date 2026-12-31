mod given;
mod left;

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const PROMPTS: &str = include_str!("../../../library/prompts.toml");

static NEXT_PROJECT: AtomicUsize = AtomicUsize::new(0);

const PASS: &str = r#"{ gate = "command_succeed", run = "exit 0" }"#;
const NEEDS_OK: &str = r#"{ gate = "command_succeed", run = "test -f ok" }"#;
const REVIEW: &str = r#"{ gate = "agent_review" }"#;
const USER: &str = r#"{ gate = "user_review" }"#;

// Waits for the test to write `ok`, and ends when the test's folder is deleted.
const WAITS: &str = "touch asking; while [ -f asking ] && [ ! -f ok ]; do sleep 0.05; done";

const REVIEWER: &str = r#"brief=$(cat)
printf '%s\n' "$brief" > brief.txt
id=$(printf '%s\n' "$brief" | tail -n 1 | sed -n 's/^unlock id: //p')
case $brief in
"Your reply did not quote "*)
  printf '%s\n' "$brief" > sent-back.txt
  sed "s/ID/$id/" resent
  exit
  ;;
esac
echo run >> reviews.txt
echo $$ > reviewing.part
mv reviewing.part reviewing
while [ -f slow ]; do sleep 0.05; done
if [ -f answer ]; then sed "s/ID/$id/" answer; else printf '{"verdict": "approve", "id": "%s"}\n' "$id"; fi
"#;

struct Run {
  code: i32,
  text: String,
}

impl From<Output> for Run {
  fn from(output: Output) -> Run {
    Run {
      code: output.status.code().unwrap_or(-1),
      text: format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr)),
    }
  }
}

struct Project {
  root: PathBuf,
}

impl Drop for Project {
  fn drop(&mut self) {
    let _ = fs::remove_dir_all(&self.root);
    left::nothing_in(&self.root);
  }
}

impl Project {
  fn new() -> Project {
    let number = NEXT_PROJECT.fetch_add(1, Ordering::SeqCst);
    Project::named(&format!("saga-stop-go-{}-{}", std::process::id(), number))
  }

  fn named(folder: &str) -> Project {
    let root = std::env::temp_dir().join(folder);
    let _ = fs::remove_dir_all(&root);
    let project = Project { root };
    project.write("quoted.txt", "a quoted line\n");
    project.write("config-home/saga/prompts.toml", PROMPTS);
    project.write("reviewer.sh", REVIEWER);
    project.write("builder.sh", "cat > build-brief.txt\necho run >> builds.txt\n");
    project.cap(5);
    project
  }

  fn cap(&self, cap: usize) {
    self.write(".saga/config.toml", &format!("[saga]\nround_cap = {}\nhooks.read = \"sh reviewer.sh\"\nhooks.write = \"sh builder.sh\"\n", cap));
  }

  fn write(&self, path: &str, text: &str) {
    let full = self.root.join(path);
    fs::create_dir_all(full.parent().unwrap()).unwrap();
    fs::write(full, text).unwrap();
  }

  fn remove(&self, path: &str) {
    fs::remove_file(self.root.join(path)).unwrap();
  }

  fn lines(&self, path: &str) -> usize {
    fs::read_to_string(self.root.join(path)).map_or(0, |text| text.lines().count())
  }

  fn command(&self, args: &[&str]) -> Command {
    self.command_of(Path::new(env!("CARGO_BIN_EXE_saga")), args)
  }

  fn command_of(&self, program: &Path, args: &[&str]) -> Command {
    if args != ["init"] {
      given::rules(&self.root);
    }
    let mut command = Command::new(program);
    command.env_remove("SAGA_CHECK").env_remove("SAGA_STATE").args(args).current_dir(&self.root);
    command.env("XDG_STATE_HOME", self.root.join("state-home")).env("XDG_CONFIG_HOME", self.root.join("config-home"));
    command
  }

  // Starts a saga next to any already started, as a project from before the rule of one saga holds them,
  // by setting the others' state aside while it starts.
  fn beside(&self, args: &[&str]) -> Run {
    let (state, aside) = (self.root.join(".saga/state"), self.root.join(".saga/aside"));
    fs::create_dir_all(&state).unwrap();
    fs::rename(&state, &aside).unwrap();
    let run = self.saga(args);
    for entry in fs::read_dir(&aside).unwrap() {
      let entry = entry.unwrap();
      fs::rename(entry.path(), state.join(entry.file_name())).unwrap();
    }
    fs::remove_dir(&aside).unwrap();
    assert_eq!(run.code, 0, "{}", run.text);
    run
  }

  fn saga(&self, args: &[&str]) -> Run {
    Run::from(self.command(args).output().unwrap())
  }

  fn spawn(&self, args: &[&str]) -> Running {
    running(&mut self.command(args))
  }

  fn start(&self, name: &str, text: &str) {
    self.write(&format!("sagas/{}.toml", name), text);
    let run = self.beside(&["start", name]);
    assert_eq!(run.code, 0, "{}", run.text);
  }

  fn status(&self, name: &str) -> String {
    self.saga(&["status", "--saga", name]).text
  }

  fn state(&self, name: &str) -> String {
    let list = self.saga(&["status", "--list"]);
    assert_eq!(list.code, 0, "{}", list.text);
    let line = list.text.lines().find(|line| line.starts_with(&format!("{} ", name))).unwrap_or_default();
    String::from(line.split(' ').nth(1).unwrap_or_default())
  }

  fn id(&self, name: &str) -> String {
    let text = self.status(name);
    let id = text.lines().find_map(|line| line.strip_prefix("id: ")).map(String::from);
    id.unwrap_or_else(|| panic!("no id in {}", text))
  }

  fn requests_folder(&self) -> PathBuf {
    let root = fs::canonicalize(&self.root).unwrap();
    self.root.join("state-home/saga/unlock").join(root.strip_prefix("/").unwrap()).join("saga")
  }

  // How many requests the window would show for this project.
  fn requests(&self) -> usize {
    fs::read_dir(self.requests_folder()).map_or(0, |entries| entries.count())
  }

  // Leaves a request of a kind only an older saga files.
  fn old_request(&self, kind: &str) -> String {
    let id = String::from("00000000000000aa");
    fs::create_dir_all(self.requests_folder()).unwrap();
    let text = format!("tool = \"saga\"\nproject = \"{}\"\nkind = \"{}\"\ntitle = \"ship: Ship\"\ndetail = \"\"\n", self.root.display(), kind);
    fs::write(self.requests_folder().join(format!("{}.toml", id)), text).unwrap();
    id
  }

  fn answer(&self, line: &str) {
    self.write("answer", &format!("{}\n", line));
  }

  fn rejects(&self, findings: &[&str]) {
    let findings: Vec<String> = findings
      .iter()
      .map(|finding| format!(r#"{{"rule": "it works", "at": "quoted.txt:1", "lines": "a quoted line", "problem": "{}", "level": "certain", "harm": "high"}}"#, finding))
      .collect();
    self.answer(&format!(r#"{{"verdict": "reject", "id": "ID", "findings": [{}]}}"#, findings.join(", ")));
  }

  fn escalates(&self, reason: &str) {
    self.answer(&format!(r#"{{"verdict": "escalate", "id": "ID", "reason": "{}"}}"#, reason));
  }
}

fn saga_of(name: &str, steps: &[(&str, &str)]) -> String {
  let mut text = format!("version = 1\nname = \"{}\"\n", name);
  for (prompt, check) in steps {
    text.push_str(&format!("\n[[step]]\nprompt = \"{}\"\ncheck = {}\n", prompt, check));
  }
  text
}

fn shipping(steps: &[(&str, &str)]) -> Project {
  let project = Project::new();
  project.start("ship", &saga_of("Ship", steps));
  project
}

fn eventually(mut ready: impl FnMut() -> bool) -> bool {
  for _ in 0..400 {
    if ready() {
      return true;
    }
    std::thread::sleep(Duration::from_millis(25));
  }
  false
}

struct Printed {
  seen: Arc<Mutex<Vec<u8>>>,
  reader: std::thread::JoinHandle<()>,
}

impl Printed {
  fn follow(mut from: impl Read + Send + 'static) -> Printed {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&seen);
    let reader = std::thread::spawn(move || {
      let mut buffer = [0u8; 4096];
      while let Ok(count @ 1..) = from.read(&mut buffer) {
        kept.lock().unwrap().extend_from_slice(&buffer[..count]);
      }
    });
    Printed { seen, reader }
  }

  fn text(&self) -> String {
    String::from_utf8_lossy(&self.seen.lock().unwrap()).into_owned()
  }
}

struct Running {
  child: Child,
  stdout: Printed,
  stderr: Printed,
}

impl Drop for Running {
  fn drop(&mut self) {
    let _ = self.child.kill();
    let _ = self.child.wait();
  }
}

fn running(command: &mut Command) -> Running {
  let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
  let stdout = Printed::follow(child.stdout.take().unwrap());
  let stderr = Printed::follow(child.stderr.take().unwrap());
  Running { child, stdout, stderr }
}

fn finished(mut running: Running) -> Run {
  let ended = eventually(|| running.child.try_wait().unwrap().is_some());
  let text = || format!("{}{}", running.stdout.text(), running.stderr.text());
  assert!(ended, "still running after:\n{}", text());
  assert!(eventually(|| running.stdout.reader.is_finished() && running.stderr.reader.is_finished()), "output still open after:\n{}", text());
  let text = text();
  Run {
    code: running.child.wait().unwrap().code().unwrap_or(-1),
    text,
  }
}

fn has(text: &str, wanted: &str) {
  assert!(text.contains(wanted), "no {:?} in:\n{}", wanted, text);
}

fn lacks(text: &str, unwanted: &str) {
  assert!(!text.contains(unwanted), "{:?} in:\n{}", unwanted, text);
}

mod beginning {
  use super::*;

  #[test]
  fn start_begins_the_first_step_asks_nobody_and_runs_no_gate_itself() {
    let project = Project::new();
    project.write("sagas/ship.toml", &saga_of("Ship", &[("First", r#"{ gate = "command_succeed", run = "touch ran" }"#)]));

    let start = project.saga(&["start", "ship"]);

    assert_eq!(start.code, 0, "{}", start.text);
    has(&start.text, "Ship: running step 1 of 1\nstate: ");
    assert!(start.text.ends_with("next: run saga go\n"), "{}", start.text);
    assert!(!project.root.join("ran").exists());
    assert_eq!(project.state("ship"), "running");
    assert_eq!(project.requests(), 0);
  }

  #[test]
  fn a_run_an_older_saga_left_waiting_to_begin_goes_from_its_first_step() {
    let project = Project::new();
    project.start("ship", &saga_of("Ship", &[("First", PASS), ("Second", NEEDS_OK)]));
    let text = fs::read_to_string(project.root.join(".saga/state/ship.toml")).unwrap();
    let state: Vec<&str> = text.lines().filter(|line| ["saga = ", "run = ", "hash = ", "shared = "].iter().any(|kept| line.starts_with(kept))).collect();
    project.write(".saga/state/ship.toml", &format!("{}\nwaiting = true\n", state.join("\n")));
    project.old_request("begin");

    let status = project.saga(&["status"]);
    let go = project.saga(&["go"]);

    assert_eq!(status.code, 1, "{}", status.text);
    has(&status.text, "Ship: running step 1 of 2\n");
    has(&go.text, "passed step 1\nShip: stopped at step 2 of 2, for the agent\n");
    assert_eq!(project.requests(), 0);
  }

  #[test]
  fn an_end_or_a_restore_an_older_saga_still_asks_is_dropped_and_changes_nothing() {
    let project = shipping(&[("First", NEEDS_OK)]);
    for kind in ["end", "restore"] {
      project.write(&format!(".saga/state/ship.{}", kind), "run = \"1\"\nabout = \"done\"\nat = 1\n");
      let id = project.old_request(kind);

      let pressed = project.saga(&["accept", "--id", &id]);

      assert_eq!(pressed.code, 2, "{}", pressed.text);
      assert_eq!(project.requests(), 0, "{}", kind);
      assert_eq!(project.state("ship"), "running");
    }
  }
}

mod the_agents_stop {
  use super::*;

  #[test]
  fn a_failed_check_stops_for_the_agent_with_the_whole_block() {
    let project = shipping(&[("First", PASS), ("Second", NEEDS_OK)]);

    let go = project.saga(&["go"]);

    assert_eq!(go.code, 2, "{}", go.text);
    has(
      &go.text,
      "Ship: stopped at step 2 of 2, for the agent\nsince your last answer:\n  passed 1. First\nstop: check failed: exit status: 1, expected 0\nprompt: Second\n",
    );
    has(&go.text, "prompt: Second\ncheck: command `test -f ok` must pass\n\nhint: saga runs this check again when you go\nrule: ");
    assert!(go.text.ends_with("next: fix what failed, then run saga go\n"), "{}", go.text);
    assert_eq!(project.state("ship"), "agent");
  }

  #[test]
  fn status_shows_the_same_stop_and_exits_1() {
    let project = shipping(&[("Second", NEEDS_OK)]);
    project.saga(&["go"]);

    let status = project.saga(&["status"]);

    assert_eq!(status.code, 1, "{}", status.text);
    has(&status.text, "Ship: stopped at step 1 of 1, for the agent\nstop: check failed: exit status: 1, expected 0\n");
    has(&status.text, "prompt: Second\ncheck: command `test -f ok` must pass\n");
    assert!(status.text.ends_with("next: fix what failed, then run saga go\n"), "{}", status.text);
  }

  #[test]
  fn going_after_the_fix_runs_the_check_again_and_goes_on() {
    let project = shipping(&[("First", NEEDS_OK), ("Second", PASS)]);
    project.saga(&["go"]);
    project.write("ok", "");

    let go = project.saga(&["go"]);

    assert_eq!(go.code, 0, "{}", go.text);
    has(&go.text, "passed step 1\npassed step 2\n");
    has(&go.text, "Ship: complete\n");
    assert_eq!(project.state("ship"), "complete");
  }

  #[test]
  fn a_bare_go_leaves_the_agents_stop_alone_when_several_sagas_are_started() {
    let project = Project::new();
    let counted = r#"{ gate = "command_succeed", run = "echo run >> runs.txt; test -f ok" }"#;
    project.start("ship", &saga_of("Ship", &[("First", counted)]));
    project.start("dock", &saga_of("Dock", &[("Other", USER)]));
    project.saga(&["go", "--saga", "ship"]);
    assert_eq!(project.lines("runs.txt"), 1);

    let bare = project.saga(&["go"]);
    let after_bare = project.lines("runs.txt");
    let named = project.saga(&["go", "--saga", "ship"]);

    assert_eq!(bare.code, 2, "{}", bare.text);
    has(&bare.text, "next: fix what failed, then run saga go --saga ship\n");
    assert_eq!(after_bare, 1);
    assert_eq!(named.code, 2, "{}", named.text);
    assert_eq!(project.lines("runs.txt"), 2);
  }

  #[test]
  fn a_steps_own_next_replaces_the_line_while_the_agent_works_it() {
    let project = Project::new();
    project.start("ship", &format!("{}next = \"write ok, then go\"\n", saga_of("Ship", &[("First", NEEDS_OK)])));

    let go = project.saga(&["go"]);

    assert!(go.text.ends_with("next: write ok, then go\n"), "{}", go.text);
  }
}

mod the_round_cap {
  use super::*;

  #[test]
  fn the_first_check_of_a_step_counts_nothing() {
    let project = Project::new();
    project.cap(2);
    project.start("ship", &saga_of("Ship", &[("First", NEEDS_OK)]));

    let stuck: Vec<bool> = (0..3).map(|_| project.saga(&["go"]).text.contains("stop: stuck: ")).collect();

    assert_eq!(stuck, [false, false, true]);
    has(&project.status("ship"), "Ship: stopped at step 1 of 1, for the agent\nstop: stuck: ");
    assert_eq!(project.saga(&["status"]).code, 1);
    assert_eq!(project.requests(), 0);
  }

  fn capped() -> Project {
    let project = Project::new();
    project.cap(1);
    project.start("ship", &saga_of("Ship", &[("First", NEEDS_OK), ("Second", PASS)]));
    project.saga(&["go"]);
    project.saga(&["go"]);
    has(&project.status("ship"), "stop: stuck: ");
    project
  }

  #[test]
  fn going_on_a_stuck_step_starts_its_count_over_and_passes_no_failure() {
    let project = capped();

    let again = project.saga(&["go"]);

    assert_eq!(again.code, 2, "{}", again.text);
    has(&again.text, "stop: stuck: failed once: ");
    lacks(&again.text, "passed step 1");
    assert_eq!(project.state("ship"), "agent");
  }

  #[test]
  fn a_stuck_step_leaves_nothing_to_accept_or_reject() {
    let project = capped();

    let accept = project.saga(&["accept"]);
    let reject = project.saga(&["reject", "write ok by hand"]);

    assert_eq!((accept.code, reject.code), (2, 2), "{}{}", accept.text, reject.text);
    has(&accept.text, "nothing waits for the user\n");
    has(&project.status("ship"), "stop: stuck: ");
  }

  #[test]
  fn going_on_a_stuck_step_whose_check_now_passes_goes_on() {
    let project = capped();
    project.write("ok", "");

    let go = project.saga(&["go"]);

    assert_eq!(go.code, 0, "{}", go.text);
    assert_eq!(project.state("ship"), "complete");
  }

  #[test]
  fn a_review_rejected_at_the_cap_is_stuck_and_starts_no_fix() {
    let project = Project::new();
    project.cap(1);
    project.write("chapters/prove.toml", &saga_of("Prove", &[("Prove it", r#"{ gate = "command_succeed", run = "echo run >> fixes.txt" }"#)]));
    project.start("ship", &format!("{}on_dirty = \"prove\"\n", saga_of("Ship", &[("Review it", REVIEW)])));
    project.rejects(&["wrong"]);

    let go = project.saga(&["go"]);

    assert_eq!(go.code, 2, "{}", go.text);
    has(&go.text, "for the agent\n");
    has(&go.text, "stop: stuck: ");
    assert_eq!(project.lines("fixes.txt"), 0);
    assert_eq!(project.requests(), 0);
  }
}

mod reviews {
  use super::*;

  #[test]
  fn a_rejection_stops_for_the_agent_with_its_findings() {
    let project = shipping(&[("Review it", REVIEW), ("After", PASS)]);
    project.rejects(&["wrong", "worse"]);

    let go = project.saga(&["go"]);

    assert_eq!(go.code, 2, "{}", go.text);
    has(&go.text, "Ship: stopped at step 1 of 2, round 2, for the agent\nstop: review rejected\nprompt: Review it\n");
    has(
      &go.text,
      "finding: 1. high harm, certain: quoted.txt:1: wrong (rule: it works)\nfinding: 2. high harm, certain: quoted.txt:1: worse (rule: it works)\n",
    );
    has(&go.text, "hint: going closes these findings and starts the next review; write why into .saga/decisions.md for any you will not fix\n");
    assert!(go.text.ends_with("next: fix each finding, then run saga go\n"), "{}", go.text);
  }

  #[test]
  fn each_review_round_leaves_one_checkpoint_the_one_the_state_names() {
    let project = shipping(&[("Review it", REVIEW), ("After", NEEDS_OK)]);
    project.rejects(&["wrong"]);
    project.saga(&["go"]);
    project.saga(&["go"]);

    let left: Vec<_> = fs::read_dir(project.root.join(".saga/checkpoints")).unwrap().map(|file| file.unwrap().file_name()).collect();

    assert_eq!(left.len(), 1, "{:?}", left);
    has(&fs::read_to_string(project.root.join(".saga/state/ship.toml")).unwrap(), left[0].to_str().unwrap());
  }

  #[test]
  fn going_closes_the_findings_and_starts_the_next_review() {
    let project = shipping(&[("Review it", REVIEW)]);
    project.rejects(&["wrong"]);
    project.saga(&["go"]);
    project.remove("answer");

    let go = project.saga(&["go"]);
    let steps = project.saga(&["status", "--steps", "--saga", "ship"]).text;

    assert_eq!(go.code, 0, "{}", go.text);
    has(&go.text, "reviewed 1. Review it (approved, 2 rounds)");
    assert_eq!(project.lines("reviews.txt"), 2);
    has(&steps, "  passed  1. Review it (2 rounds)\n");
    has(&steps, "      answered 1. high harm, certain: quoted.txt:1: wrong (rule: it works)\n");
  }

  #[test]
  fn an_open_finding_reads_open_in_the_step_list() {
    let project = shipping(&[("Review it", REVIEW)]);
    project.rejects(&["wrong"]);
    project.saga(&["go"]);

    let steps = project.saga(&["status", "--steps", "--saga", "ship"]);

    assert_eq!(steps.code, 1, "{}", steps.text);
    has(&steps.text, "  active  1. Review it (round 2)\n");
    has(&steps.text, "    stop     review rejected\n");
    has(&steps.text, "      open     1. high harm, certain: quoted.txt:1: wrong (rule: it works)\n");
  }

  #[test]
  fn fixes_run_one_at_a_time_and_the_findings_stay_open_until_the_last_passes() {
    let project = Project::new();
    project.write(
      "chapters/prove.toml",
      &saga_of(
        "Prove",
        &[("Reproduce it", r#"{ gate = "command_succeed", run = "test -f proof" }"#), ("Fix it", r#"{ gate = "command_succeed", run = "test -f fixed" }"#)],
      ),
    );
    project.start("ship", &format!("{}on_dirty = \"prove\"\n", saga_of("Ship", &[("Review it", REVIEW)])));
    project.rejects(&["wrong"]);

    let rejected = project.saga(&["go"]);
    has(&rejected.text, "Ship: stopped at step 1 of 1, fix 1 of 2, round 2, for the agent\nstop: review rejected\nprompt: Reproduce it\n");
    has(&rejected.text, "finding: 1. high harm, certain: quoted.txt:1: wrong (rule: it works)\n");
    has(&rejected.text, "hint: going runs this fix's check; the review runs again once every fix passes\n");

    project.write("proof", "");
    let second = project.saga(&["go"]);
    assert_eq!(second.code, 2, "{}", second.text);
    has(&second.text, "passed fix 1\n");
    has(&second.text, "fix 2 of 2, round 2, for the agent\n");
    has(&second.text, "prompt: Fix it\n");
    has(&second.text, "finding: 1. high harm, certain: quoted.txt:1: wrong (rule: it works)\n");
    assert_eq!(project.lines("reviews.txt"), 1);

    project.write("fixed", "");
    project.remove("answer");
    let last = project.saga(&["go"]);
    assert_eq!(last.code, 0, "{}", last.text);
    assert_eq!(project.lines("reviews.txt"), 2);
    assert_eq!(project.state("ship"), "complete");
  }

  #[test]
  fn a_rejection_waits_for_the_agent_before_a_builder_writes_the_fix() {
    let project = Project::new();
    project.write("chapters/repair.toml", &saga_of("Repair", &[("Repair it", r#"{ gate = "agent_build", run = "exit 0" }"#)]));
    project.start("ship", &format!("{}on_dirty = \"repair\"\n", saga_of("Ship", &[("Review it", REVIEW)])));
    project.rejects(&["wrong"]);

    let rejected = project.saga(&["go"]);
    let builds_before = project.lines("builds.txt");
    project.remove("answer");
    let go = project.saga(&["go"]);

    assert_eq!(rejected.code, 2, "{}", rejected.text);
    assert_eq!(builds_before, 0);
    assert_eq!(go.code, 0, "{}", go.text);
    assert_eq!(project.lines("builds.txt"), 1);
    has(
      &fs::read_to_string(project.root.join("build-brief.txt")).unwrap(),
      "Findings to fix:\n1. high harm, certain: quoted.txt:1: wrong (rule: it works)",
    );
  }

  #[test]
  fn an_escalated_review_stops_for_the_agent_and_is_reviewed_again_when_it_goes() {
    let project = shipping(&[("Review it", REVIEW), ("After", PASS)]);
    project.escalates("should search match labels");

    let go = project.saga(&["go"]);
    let asked = project.requests();
    project.remove("answer");
    let again = project.saga(&["go"]);

    assert_eq!(go.code, 2, "{}", go.text);
    has(&go.text, "Ship: stopped at step 1 of 2, for the agent\nstop: stuck: should search match labels\n");
    assert_eq!(asked, 0);
    assert_eq!(again.code, 0, "{}", again.text);
    has(&again.text, "passed step 1\n");
  }

  #[test]
  fn a_reviewer_that_ends_with_no_answer_leaves_the_step_stuck() {
    let project = shipping(&[("Review it", REVIEW)]);
    project.answer("looks fine to me");

    let go = project.saga(&["go"]);

    assert_eq!(go.code, 2, "{}", go.text);
    has(&go.text, "stop: stuck: the reviewer gave no answer\n");
    assert_eq!(project.requests(), 0);
  }

  #[test]
  fn the_brief_carries_the_agents_claims_and_ends_with_the_id() {
    let project = shipping(&[("Review it", REVIEW)]);
    project.write(".saga/decisions.md", "finding 1 waits for the export chapter\n");

    project.saga(&["go"]);

    let brief = fs::read_to_string(project.root.join("brief.txt")).unwrap();
    has(&brief, "Settled decisions the work follows:\nfinding 1 waits for the export chapter\n");
    assert!(brief.lines().last().unwrap_or_default().starts_with("unlock id: "), "{}", brief);
    lacks(&brief, "PLAN.md");
    lacks(&brief, "saga unlock");
    lacks(&brief, "declined");
  }
}

mod the_users_stop {
  use super::*;

  #[test]
  fn a_user_step_asks_for_a_sign_off_and_runs_nothing_after_it() {
    let project = shipping(&[("Show it", USER), ("After", r#"{ gate = "command_succeed", run = "touch ran" }"#)]);

    let go = project.saga(&["go"]);

    assert_eq!(go.code, 0, "{}", go.text);
    has(&go.text, "Ship: stopped at step 1 of 2, for the user\nstop: sign-off: Show it\nid: ");
    has(&go.text, "prompt: Show it\n");
    assert!(go.text.ends_with("next: show the user the work, then stop\n"), "{}", go.text);
    assert!(!project.root.join("ran").exists());
  }

  #[test]
  fn accepting_a_sign_off_passes_the_step() {
    let project = shipping(&[("Show it", USER), ("After", PASS)]);
    project.saga(&["go"]);

    let accept = project.saga(&["accept"]);

    assert_eq!(accept.code, 0, "{}", accept.text);
    has(&accept.text, "passed step 1\nShip: running step 2 of 2\n");
  }

  #[test]
  fn carrying_on_after_an_accept_runs_the_next_gates_and_reruns_none_the_agent_has_not_answered() {
    let project = shipping(&[("Show it", USER), ("Next", PASS), ("Fix it", r#"{ gate = "command_succeed", run = "echo run >> runs; test -f ok" }"#)]);
    project.saga(&["go"]);
    project.saga(&["accept"]);

    let first = project.saga(&["go", "--saga", "ship", "--carry-on"]);
    let again = project.saga(&["go", "--saga", "ship", "--carry-on"]);

    has(&first.text, "passed step 2\nShip: stopped at step 3 of 3, for the agent\nsince your last answer:\n  passed 2. Next\nstop: check failed: ");
    has(&again.text, "Ship: stopped at step 3 of 3, for the agent\nstop: check failed: ");
    assert_eq!((first.code, again.code, project.lines("runs")), (2, 2, 1));
  }

  #[test]
  fn findings_met_while_carrying_on_are_shown_before_the_agent_answers_them() {
    let project = shipping(&[("Show it", USER), ("Review it", REVIEW)]);
    project.rejects(&["the first finding"]);
    project.saga(&["go"]);
    project.saga(&["accept"]);
    project.saga(&["go", "--saga", "ship", "--carry-on"]);

    let shown = project.saga(&["go", "--saga", "ship"]);
    let shown_at = project.lines("reviews.txt");
    project.saga(&["go", "--saga", "ship"]);

    has(&shown.text, "the first finding");
    assert_eq!((shown_at, project.lines("reviews.txt")), (1, 2));
  }

  #[test]
  fn a_run_the_window_starts_again_leaves_findings_nobody_has_read_to_the_agent() {
    let project = shipping(&[("Show it", USER), ("Review it", REVIEW)]);
    project.rejects(&["the first finding"]);
    project.saga(&["go"]);
    project.saga(&["accept"]);
    project.saga(&["go", "--saga", "ship", "--carry-on"]);
    let listed = project.saga(&["status", "--list"]).text;
    let run = listed.trim().rsplit(' ').next().unwrap();

    let again = project.saga(&["go", "--saga", "ship", "--run", run]);
    let reviews = project.lines("reviews.txt");
    let shown = project.saga(&["go", "--saga", "ship"]);

    assert_eq!((again.code, reviews), (2, 1), "{}", again.text);
    has(&again.text, "ship holds findings its agent has yet to read; saga go shows them first");
    has(&shown.text, "the first finding");
    assert_eq!(project.lines("reviews.txt"), 1);
  }

  #[test]
  fn a_check_that_failed_after_an_approval_while_carrying_on_runs_again_at_the_agents_first_go() {
    let project = shipping(&[("Show it", USER), ("Review it", REVIEW), ("Fix it", NEEDS_OK)]);
    project.saga(&["go"]);
    project.saga(&["accept"]);
    let carried = project.saga(&["go", "--saga", "ship", "--carry-on"]);
    project.write("ok", "");

    let go = project.saga(&["go", "--saga", "ship"]);

    has(&carried.text, "stopped at step 3 of 3, for the agent");
    has(&go.text, "Ship: complete");
  }

  #[test]
  fn carrying_on_leaves_a_paused_saga_paused_and_needs_a_saga_s_name() {
    let project = shipping(&[("Ship it", r#"{ gate = "command_succeed", run = "touch ran" }"#)]);
    project.saga(&["stop", "--saga", "ship"]);

    let paused = project.saga(&["go", "--saga", "ship", "--carry-on"]);
    let unnamed = project.saga(&["go", "--carry-on"]);

    assert_eq!((paused.code, unnamed.code), (0, 2), "{}", paused.text);
    assert_eq!((project.state("ship").as_str(), project.root.join("ran").exists()), ("paused", false));
    has(&unnamed.text, "usage: saga ");
  }

  #[test]
  fn rejecting_a_sign_off_hands_the_reason_to_the_agent_and_going_asks_again() {
    let project = shipping(&[("Show it", USER)]);
    project.saga(&["go"]);
    let first = project.id("ship");

    let reject = project.saga(&["reject", "--id", &first, "the empty state needs a message"]);
    assert_eq!(reject.code, 0, "{}", reject.text);
    has(
      &reject.text,
      "rejected step 1: the empty state needs a message\nShip: stopped at step 1 of 1, round 2, for the agent\nstop: rejected by the user\n",
    );
    has(&reject.text, "finding: 1. the empty state needs a message\n");
    has(&reject.text, "hint: going asks the user again\n");

    let go = project.saga(&["go"]);
    assert_eq!(go.code, 0, "{}", go.text);
    has(&go.text, "stop: sign-off: Show it\n");
    assert_ne!(project.id("ship"), first);

    let stale = project.saga(&["accept", "--id", &first]);
    assert_eq!(stale.code, 2, "{}", stale.text);
    has(&stale.text, &format!("request {} is stale: the window shows the current one\n", first));
    assert_eq!(project.state("ship"), "user");
  }

  #[test]
  fn a_reject_needs_a_reason_on_one_line() {
    let project = shipping(&[("Show it", USER)]);
    project.saga(&["go"]);

    for args in [&["reject"][..], &["reject", ""], &["reject", "  "]] {
      let run = project.saga(args);
      assert_eq!(run.code, 2, "{:?}: {}", args, run.text);
      has(&run.text, "a reject needs its reason\n");
    }
    for reason in ["one\ntwo", "fix this\n", "\tfix this"] {
      let broken = project.saga(&["reject", reason]);
      assert_eq!(broken.code, 2, "{:?}: {}", reason, broken.text);
      has(&broken.text, "a reject reason must be one line with no control characters\n");
    }
    assert_eq!(project.state("ship"), "user");
  }

  #[test]
  fn an_answer_with_nothing_waiting_is_refused() {
    let project = shipping(&[("First", NEEDS_OK)]);
    project.saga(&["go"]);

    for args in [&["accept"][..], &["reject", "no"]] {
      let run = project.saga(args);
      assert_eq!(run.code, 2, "{:?}: {}", args, run.text);
      has(&run.text, "nothing waits for the user\n");
    }
  }

  #[test]
  fn an_answer_with_several_waiting_names_each_and_takes_the_one_given() {
    let project = Project::new();
    project.start("ship", &saga_of("Ship", &[("Show it", USER)]));
    project.start("dock", &saga_of("Dock", &[("Show it", USER)]));
    let (ship, dock) = (project.id("ship"), project.id("dock"));

    let bare = project.saga(&["accept"]);
    let named = project.saga(&["accept", "--id", &dock]);

    assert_eq!(bare.code, 2, "{}", bare.text);
    has(&bare.text, "several sagas wait for the user: name one with --id\n");
    has(&bare.text, &format!("{} ship: Show it\n", ship));
    has(&bare.text, &format!("{} dock: Show it\n", dock));
    assert_eq!(named.code, 0, "{}", named.text);
    assert_eq!((project.state("ship"), project.state("dock")), (String::from("user"), String::from("complete")));
  }

  #[test]
  fn a_question_is_filed_for_the_window_under_the_id_status_prints() {
    let project = shipping(&[("Show it", USER)]);
    project.saga(&["go"]);
    let unlock = project.root.join("state-home/saga/unlock");
    let root = fs::canonicalize(&project.root).unwrap();
    let file = |id: &str| unlock.join(root.strip_prefix("/").unwrap()).join("saga").join(format!("{}.toml", id));
    let id = project.id("ship");

    let text = fs::read_to_string(file(&id)).unwrap();
    has(&text, "kind = \"sign-off\"");
    project.saga(&["accept", "--id", &id]);
    assert!(!file(&id).exists());
  }

  #[test]
  fn an_end_and_a_restore_happen_at_once_and_ask_nobody() {
    let project = shipping(&[("First", NEEDS_OK)]);
    project.saga(&["go"]);

    let end = project.saga(&["end", "--reason", "moved elsewhere", "ship"]);
    let after_end = project.requests();
    let restore = project.saga(&["restore", "ship"]);

    assert_eq!((end.code, restore.code), (0, 0), "{}{}", end.text, restore.text);
    has(&end.text, "ended ship\n");
    has(&restore.text, "restored ship run ");
    assert_eq!((after_end, project.requests()), (0, 0));
    assert_eq!(project.state("ship"), "agent");
  }

  #[test]
  fn an_end_removes_its_own_checkpoints_and_a_restore_makes_one() {
    let project = Project::new();
    let left = || {
      let mut names: Vec<_> = fs::read_dir(project.root.join(".saga/checkpoints")).unwrap().map(|file| file.unwrap().file_name().into_string().unwrap()).collect();
      names.sort();
      names
    };
    project.start("ship-more", &saga_of("Ship more", &[("First", NEEDS_OK)]));
    let other = left();
    let when = format!("version = 1\nname = \"Ship\"\n\n[[step]]\nprompt = \"First\"\nwhen = \"echo yes\"\ncheck = {}\n", NEEDS_OK);
    project.start("ship", &when);
    project.saga(&["go", "--saga", "ship"]);
    assert_eq!(left().len(), 3, "{:?}", left());

    let end = project.saga(&["end", "--reason", "moved elsewhere", "ship"]);

    assert_eq!((end.code, left()), (0, other), "{}", end.text);
    project.saga(&["restore", "ship"]);
    let state = fs::read_to_string(project.root.join(".saga/state/ship.toml")).unwrap();
    assert_eq!(left().iter().filter(|name| state.contains(name.as_str())).count(), 1, "{:?}", left());
  }

  #[test]
  fn starting_over_removes_the_checkpoint_of_the_run_before() {
    let project = shipping(&[("First", NEEDS_OK)]);
    project.saga(&["go"]);

    let started = project.saga(&["start", "--force", "ship"]);

    assert_eq!(started.code, 0, "{}", started.text);
    let left: Vec<_> = fs::read_dir(project.root.join(".saga/checkpoints")).unwrap().map(|file| file.unwrap().file_name()).collect();
    assert_eq!(left.len(), 1, "{:?}", left);
    has(&fs::read_to_string(project.root.join(".saga/state/ship.toml")).unwrap(), left[0].to_str().unwrap());
  }

  #[test]
  fn an_end_takes_the_waiting_sign_off_with_it() {
    let project = shipping(&[("Show it", USER)]);
    assert_eq!(project.requests(), 1);

    let end = project.saga(&["end", "--reason", "moved elsewhere", "ship"]);

    assert_eq!(end.code, 0, "{}", end.text);
    assert_eq!(project.requests(), 0);
  }
}

mod approving_for_the_user {
  use super::*;

  const USER_ONLY: &str = r#"{ gate = "user_review", user_only = true }"#;
  const ON: &str = "[saga]\napprove_for_me = true\n";
  const OFF: &str = "[saga]\napprove_for_me = false\n";
  const GLOBAL: &str = "config-home/saga/config.toml";

  fn away(steps: &[(&str, &str)]) -> Project {
    let project = Project::new();
    project.write(GLOBAL, ON);
    project.start("ship", &saga_of("Ship", steps));
    project
  }

  fn history(project: &Project) -> String {
    fs::read_to_string(project.root.join(".saga/history/ship.log")).unwrap_or_default()
  }

  fn waits(project: &Project) -> usize {
    history(project).matches("Step 1 waits for the user: sign-off: Show it\n").count()
  }

  fn request(project: &Project) -> String {
    let filed = fs::read_dir(project.requests_folder()).unwrap().next().unwrap().unwrap();
    fs::read_to_string(filed.path()).unwrap()
  }

  #[test]
  fn an_approval_passes_the_step_and_every_record_says_who_gave_it() {
    let project = away(&[("Show it", USER), ("After", NEEDS_OK)]);

    let go = project.saga(&["go"]);

    has(
      &go.text,
      "Ship: stopped at step 2 of 2, for the agent\nsince your last answer:\n  reviewed 1. Show it (approved for the user)\nstop: check failed: ",
    );
    let brief = fs::read_to_string(project.root.join("brief.txt")).unwrap();
    let said: Vec<&str> = brief.lines().take(3).collect();
    assert!(said[0].starts_with("Review step 1 of the saga Ship in ") && said[0].ends_with(": Show it"), "{}", said[0]);
    let role = "The user signs off this step and is away, so you answer for them: approve only what they would plainly accept, reject what is wrong, and escalate when it is a matter of taste, cannot be undone or you are unsure, which leaves it to them.";
    assert_eq!(said[2], role);
    has(&history(&project), "Step 1 passed: Show it (approved for the user)\n");
    lacks(&history(&project), "waits for the user");
    assert_eq!(project.requests(), 0);
  }

  #[test]
  fn an_agent_review_s_brief_and_receipt_say_nothing_of_the_user() {
    let project = away(&[("Review it", REVIEW), ("After", NEEDS_OK)]);

    let go = project.saga(&["go"]);

    has(&go.text, "  reviewed 1. Review it (approved)\n");
    lacks(&fs::read_to_string(project.root.join("brief.txt")).unwrap(), "The user signs off this step");
    lacks(&history(&project), "for the user");
  }

  #[test]
  fn a_rejection_goes_to_the_agent_and_the_reviewer_is_asked_again_after_the_fix() {
    let project = away(&[("Show it", USER), ("After", NEEDS_OK)]);
    project.rejects(&["wrong"]);

    let go = project.saga(&["go"]);

    assert_eq!((go.code, project.requests()), (2, 0), "{}", go.text);
    has(&go.text, "Ship: stopped at step 1 of 2, round 2, for the agent\nstop: review rejected\n");
    has(&go.text, "finding: 1. high harm, certain: quoted.txt:1: wrong (rule: it works)\n");
    has(&go.text, "hint: going closes these findings and starts the next review; ");

    project.remove("answer");
    let again = project.saga(&["go"]);

    has(&again.text, "  reviewed 1. Show it (approved for the user, 2 rounds)\n");
    has(
      &project.saga(&["status", "--steps"]).text,
      "  passed  1. Show it (2 rounds)\n    round 1\n      answered 1. high harm, certain: quoted.txt:1: wrong (rule: it works)\n",
    );
    assert_eq!(project.lines("reviews.txt"), 2);
    lacks(&history(&project), "waits for the user");
  }

  #[test]
  fn an_escalation_asks_the_user_with_the_reason_and_the_reviewer_is_never_asked_again() {
    let project = away(&[("Show it", USER), ("After", NEEDS_OK)]);
    project.escalates("only the user can say");

    let go = project.saga(&["go"]);

    assert_eq!(go.code, 0, "{}", go.text);
    has(&go.text, "Ship: stopped at step 1 of 2, for the user\nstop: sign-off: Show it\nid: ");
    has(&go.text, &format!("id: {}\n  left to the user: only the user can say\nprompt: Show it\n", project.id("ship")));
    has(&request(&project), "detail = \"left to the user: only the user can say\"\n");
    has(&history(&project), "Step 1 waits for the user: sign-off: Show it\n");

    project.remove("answer");
    project.saga(&["go"]);
    project.saga(&["reject", "make it red"]);
    let after_reject = project.saga(&["go"]);

    has(&after_reject.text, "for the user\nstop: sign-off: Show it\n");
    lacks(&after_reject.text, "left to the user");
    assert_eq!(project.lines("reviews.txt"), 1);

    project.saga(&["accept"]);
    let passed = history(&project);
    has(&passed, "Step 1 passed: Show it\n");
    lacks(&passed, "(approved for the user)");
  }

  #[test]
  fn a_reviewer_who_gives_no_answer_or_is_not_set_leaves_the_step_to_the_user() {
    let silent = away(&[("Show it", USER)]);
    silent.answer("thinking");
    let unset = away(&[("Show it", USER)]);
    unset.write(".saga/config.toml", "[saga]\nround_cap = 5\n");

    for (project, why) in [(silent, "the reviewer gave no answer"), (unset, "no read hook set: run saga init or add saga.hooks.read to .saga/config.toml")] {
      let go = project.saga(&["go"]);

      assert_eq!(go.code, 0, "{}", go.text);
      has(&go.text, &format!("  left to the user: {}\n", why));
      has(&history(&project), "Step 1 waits for the user: sign-off: Show it\n");
      assert_eq!((project.requests(), project.state("ship").as_str()), (1, "user"));
    }
  }

  #[test]
  fn a_rejection_at_the_round_cap_leaves_the_step_to_the_user() {
    let project = away(&[("Show it", USER)]);
    project.cap(1);
    project.rejects(&["wrong"]);

    let go = project.saga(&["go"]);

    assert_eq!(go.code, 0, "{}", go.text);
    has(&go.text, "  left to the user: failed once: review rejected: high harm, certain: quoted.txt:1: wrong (rule: it works)\n");
    lacks(&go.text, "finding: ");
  }

  #[test]
  fn a_user_only_step_asks_the_user_and_no_other_gate_takes_the_key() {
    let project = away(&[("Show it", USER_ONLY)]);

    let go = project.saga(&["go"]);

    has(&go.text, "stop: sign-off: Show it\n");
    assert_eq!((go.code, project.lines("reviews.txt")), (0, 0));

    project.write("sagas/odd.toml", &saga_of("Odd", &[("Review it", r#"{ gate = "agent_review", user_only = true }"#)]));
    let odd = project.saga(&["start", "odd"]);
    assert_eq!(odd.code, 2, "{}", odd.text);
    has(&odd.text, "user_only");
  }

  #[test]
  fn a_step_made_user_only_while_the_reviewer_works_is_not_passed_by_it() {
    let project = away(&[("Show it", USER)]);
    project.write("slow", "");
    let running = project.spawn(&["go"]);
    assert!(eventually(|| project.root.join("reviewing").exists()));
    has(&project.status("ship"), "running: review\n");
    assert_eq!(project.requests(), 0);

    project.write("sagas/ship.toml", &saga_of("Ship", &[("Show it", USER_ONLY)]));
    project.remove("slow");
    finished(running);

    project.saga(&["go"]);
    assert_eq!((project.state("ship").as_str(), project.lines("reviews.txt")), ("user", 1));
    assert_eq!(waits(&project), 1);
  }

  #[test]
  fn a_changed_setting_applies_at_the_next_go() {
    let project = shipping(&[("Show it", USER), ("Second", USER)]);
    project.saga(&["go"]);
    assert_eq!((project.state("ship").as_str(), project.requests()), ("user", 1));

    project.write(GLOBAL, ON);
    project.escalates("ask them");
    project.saga(&["go"]);
    assert_eq!((project.lines("reviews.txt"), project.state("ship").as_str()), (1, "user"));

    project.write(GLOBAL, OFF);
    project.saga(&["accept"]);
    let second = project.saga(&["go"]);

    has(&second.text, "Ship: stopped at step 2 of 2, for the user\n");
    assert_eq!(project.lines("reviews.txt"), 1);
  }

  #[test]
  fn a_setting_turned_off_before_the_review_leaves_one_line_that_the_step_waits() {
    let project = away(&[("Show it", USER)]);
    assert_eq!(waits(&project), 0);

    project.write(GLOBAL, OFF);
    project.saga(&["go", "--saga", "ship"]);
    project.saga(&["go", "--saga", "ship"]);

    assert_eq!((project.state("ship").as_str(), project.lines("reviews.txt"), waits(&project)), ("user", 0, 1));
  }

  #[test]
  fn an_edit_that_hands_a_working_step_to_the_user_leaves_one_line_that_it_waits() {
    let project = shipping(&[("Show it", NEEDS_OK)]);
    project.saga(&["go"]);
    project.write("sagas/ship.toml", &saga_of("Ship", &[("Show it", USER_ONLY)]));

    project.saga(&["go"]);
    project.saga(&["go"]);

    assert_eq!((project.state("ship").as_str(), waits(&project)), ("user", 1));
  }

  #[test]
  fn a_step_the_user_rejected_before_the_setting_came_on_stays_theirs() {
    let project = shipping(&[("Show it", USER)]);
    project.saga(&["go"]);
    project.saga(&["reject", "make it red"]);

    project.write(GLOBAL, ON);
    let go = project.saga(&["go"]);

    has(&go.text, "for the user\nstop: sign-off: Show it\n");
    assert_eq!((project.lines("reviews.txt"), project.requests()), (0, 1));
  }

  #[test]
  fn the_setting_counts_only_in_the_global_config() {
    let project = shipping(&[("Show it", USER)]);
    let features = || project.saga(&["status", "--features"]);
    assert!(features().text.starts_with("approve_for_me off\nbuilder on\n"));
    project.write(GLOBAL, ON);
    assert!(features().text.starts_with("approve_for_me on\nbuilder on\n"));

    let here = fs::canonicalize(&project.root).unwrap();
    project.write(GLOBAL, &format!("{}\n[project.\"{}\".saga]\napprove_for_me = false\n", ON, here.display()));
    assert!(features().text.starts_with("approve_for_me off\n"));

    let global = project.root.join(GLOBAL);
    project.write(GLOBAL, "[saga]\napprove_for_me = \"yes\"\n");
    let odd = features();
    assert_eq!(odd.code, 2);
    has(&odd.text, &format!("approve_for_me in {} takes true or false", global.display()));
    lacks(&odd.text, "cannot read");

    project.write(GLOBAL, OFF);
    for value in ["true", "false"] {
      project.write(".saga/config.toml", &format!("[saga]\napprove_for_me = {}\n", value));
      let local = features();
      assert_eq!(local.code, 2);
      has(&local.text, "approve_for_me in .saga/config.toml belongs in the global config");
      lacks(&local.text, "cannot read");
    }
  }
}

mod broken_and_unowned {
  use super::*;

  #[test]
  fn a_saga_whose_file_is_broken_can_be_ended() {
    let project = shipping(&[("First", NEEDS_OK)]);
    project.write("sagas/ship.toml", "version = 1\nname = ");

    let end = project.saga(&["end", "--reason", "moved elsewhere", "ship"]);

    assert_eq!(end.code, 0, "{}", end.text);
    has(&end.text, "ended ship\n");
  }

  #[test]
  fn a_saga_whose_file_names_no_known_gate_is_listed_as_the_agent_s() {
    let project = shipping(&[("First", NEEDS_OK)]);

    project.write("sagas/ship.toml", &saga_of("Ship", &[("First", r#"{ gate = "nothing" }"#)]));

    assert_eq!(project.state("ship"), "agent");
  }

  #[test]
  fn an_end_whose_runner_record_cannot_be_removed_says_so_and_finishes_once_it_can() {
    let project = shipping(&[("First", NEEDS_OK)]);
    project.write(".saga/state/ship.runners/kept", "");

    let blocked = project.saga(&["end", "--reason", "moved elsewhere", "ship"]);
    fs::remove_dir_all(project.root.join(".saga/state/ship.runners")).unwrap();
    let after = project.saga(&["status", "--list"]);

    has(&blocked.text, "cannot remove .saga/state/ship.runners");
    lacks(&after.text, "ship ");
  }

  #[test]
  fn stopping_and_driving_with_no_saga_started() {
    let project = Project::new();

    let stop = project.saga(&["stop"]);
    let driver = finished(project.spawn(&["go", "--session", "s1"]));

    assert_eq!(stop.code, 2, "{}", stop.text);
    has(&stop.text, "no saga is started");
    assert_eq!((driver.code, driver.text.as_str()), (0, ""));
  }

  #[test]
  fn a_reject_by_id_with_no_reason_is_refused() {
    let project = shipping(&[("Show it", USER)]);
    project.saga(&["go"]);
    let id = project.id("ship");

    let refused = project.saga(&["reject", "--id", &id]);

    assert_eq!(refused.code, 2, "{}", refused.text);
    has(&refused.text, "a reject needs its reason");
    assert_eq!(project.id("ship"), id);
  }

  #[test]
  fn a_session_reads_its_own_saga_then_names_who_drives_the_others() {
    let project = shipping(&[("First", NEEDS_OK)]);
    finished(project.spawn(&["go", "--session", "s1"]));
    project.start("other", &saga_of("Other", &[("First", NEEDS_OK)]));
    project.saga(&["go", "--saga", "other", "--session", "s2"]);

    let read = project.saga(&["status", "--session", "s1"]);

    has(&read.text, "Ship: stopped at step 1 of 1, for the agent\n");
    has(&read.text, "\n\nowned by s2: other\n");
  }
}

mod late_answers {
  use super::*;

  const STATE: &str = ".saga/state/ship.toml";

  fn reviewing(reviewers: &str) -> (Project, Running) {
    let project = shipping(&[("Review it", REVIEW), ("After", NEEDS_OK)]);
    project.write(".saga/config.toml", &format!("[saga]\nround_cap = 5\nhooks.read = {}\n", reviewers));
    project.write("slow", "");
    let running = project.spawn(&["go", "--saga", "ship"]);
    assert!(eventually(|| project.root.join("reviewing").exists()), "no reviewer started");
    (project, running)
  }

  fn rewrite(project: &Project, change: impl FnOnce(&mut toml::Table)) {
    let path = project.root.join(STATE);
    let mut state: toml::Table = toml::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    change(&mut state);
    // saga reads this file while the test runs, so it is replaced whole, as saga does.
    let whole = path.with_extension("rewritten");
    fs::write(&whole, toml::to_string(&state).unwrap()).unwrap();
    fs::rename(whole, path).unwrap();
  }

  #[test]
  fn a_reviewer_answering_after_its_vote_was_recorded_leaves_that_vote() {
    let (project, running) = reviewing(r#""sh reviewer.sh""#);
    rewrite(&project, |state| {
      let vote = "verdict = \"reject\"\nfindings = [{ rule = \"it works\", at = \"quoted.txt:1\", lines = \"a quoted line\", problem = \"the first vote\", level = \"certain\", harm = \"high\" }]";
      let vote = toml::Value::Table(toml::from_str(vote).unwrap());
      state["running"].as_table_mut().unwrap().insert(String::from("answer"), vote);
    });
    project.remove("slow");

    let run = finished(running);

    has(&run.text, "for the agent");
    has(&run.text, "quoted.txt:1: the first vote");
  }
}

mod editing {
  use super::*;

  const TWO: &[(&str, &str)] = &[("Show it", USER), ("After", NEEDS_OK)];

  fn files(folder: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    let mut folders = vec![folder.to_path_buf()];
    while let Some(folder) = folders.pop() {
      for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
          folders.push(path);
        } else {
          found.push((path.clone(), fs::read(&path).unwrap_or_default()));
        }
      }
    }
    found.sort();
    found
  }

  fn edited(project: &Project) -> String {
    let text = fs::read_to_string(project.root.join("sagas/ship.toml")).unwrap();
    project.write("sagas/ship.toml", &text.replace("prompt = \"After\"", "prompt = \"Afterwards\""));
    text
  }

  #[test]
  fn an_edit_asks_nobody_and_going_takes_it() {
    let project = shipping(&[("First", NEEDS_OK), ("After", PASS)]);
    project.saga(&["go"]);
    edited(&project);

    let status = project.status("ship");
    let go = project.saga(&["go", "--saga", "ship"]);

    has(&status, "Ship: stopped at step 1 of 2, for the agent\nstop: check failed: ");
    has(&go.text, "took the edited saga\n");
    has(&go.text, "Ship: stopped at step 1 of 2, for the agent\n");
    assert_eq!(project.state("ship"), "agent");
  }

  #[test]
  fn reading_an_edit_writes_nothing() {
    let project = shipping(&[("First", NEEDS_OK), ("After", PASS)]);
    project.saga(&["go"]);
    edited(&project);
    let before = files(&project.root);

    let status = project.saga(&["status"]);

    assert_eq!(status.code, 1, "{}", status.text);
    assert!(files(&project.root) == before);
  }

  #[test]
  fn an_edit_leaves_the_question_a_step_asked() {
    let project = shipping(TWO);
    project.saga(&["go"]);
    edited(&project);

    let go = project.saga(&["go"]);

    assert_eq!(go.code, 0, "{}", go.text);
    has(&go.text, "took the edited saga\n");
    has(&project.status("ship"), "stop: sign-off: Show it\n");
  }

  fn failed_once_counted() -> Project {
    let project = Project::new();
    project.cap(2);
    project.start("ship", &saga_of("Ship", &[("First", NEEDS_OK), ("After", PASS)]));
    project.saga(&["go"]);
    project.saga(&["go"]);
    assert_eq!(project.state("ship"), "agent");
    project
  }

  #[test]
  fn an_edit_keeps_the_active_step_s_failure_count() {
    let project = failed_once_counted();
    edited(&project);

    let go = project.saga(&["go"]);

    has(&go.text, "stop: stuck: failed 2 times, the last: ");
  }

  #[test]
  fn an_edit_leaves_a_stuck_step_stuck() {
    let project = failed_once_counted();
    project.saga(&["go"]);
    let title = |text: String| text.lines().find(|line| line.starts_with("stop: stuck: ")).map(String::from);
    let before = title(project.status("ship"));
    edited(&project);

    assert!(before.is_some());
    assert_eq!(title(project.status("ship")), before);
  }

  #[test]
  fn an_edit_that_hands_the_asking_step_to_a_check_takes_its_question_along() {
    let project = shipping(TWO);
    project.saga(&["go"]);
    let text = fs::read_to_string(project.root.join("sagas/ship.toml")).unwrap();
    project.write("sagas/ship.toml", &text.replacen(USER, PASS, 1));

    let go = project.saga(&["go"]);

    has(&go.text, "took the edited saga\npassed step 1\n");
    lacks(&project.status("ship"), "sign-off");
  }

  #[test]
  fn an_edit_that_turns_an_escalated_review_into_a_check_runs_the_check() {
    let project = shipping(&[("Review it", REVIEW), ("After", NEEDS_OK)]);
    project.escalates("which export format?");
    project.saga(&["go"]);
    let text = fs::read_to_string(project.root.join("sagas/ship.toml")).unwrap();
    project.write("sagas/ship.toml", &text.replacen(REVIEW, PASS, 1));

    let go = project.saga(&["go"]);

    has(&go.text, "took the edited saga\npassed step 1\n");
    lacks(&project.status("ship"), "escalated");
  }

  #[test]
  fn an_edit_that_removes_the_asking_step_takes_its_question_along() {
    let project = shipping(TWO);
    project.saga(&["go"]);
    let text = fs::read_to_string(project.root.join("sagas/ship.toml")).unwrap();
    let blocks: Vec<&str> = text.split("[[step]]").collect();
    project.write("sagas/ship.toml", &format!("{}[[step]]{}", blocks[0], blocks[2]));

    let go = project.saga(&["go"]);

    has(&go.text, "took the edited saga\n  removes Show it: waiting on you\n");
    has(&go.text, "Ship: stopped at step 1 of 1, for the agent\n");
    lacks(&project.status("ship"), "sign-off");
  }
}

mod pausing {
  use super::*;

  #[test]
  fn a_paused_saga_goes_on_only_when_named() {
    let project = shipping(&[("First", r#"{ gate = "command_succeed", run = "echo run >> runs.txt" }"#)]);

    let stop = project.saga(&["stop"]);
    let bare = project.saga(&["go"]);
    let runs_after_bare = project.lines("runs.txt");
    let session = finished(project.spawn(&["go", "--session", "s1"]));
    let runs_after_session = project.lines("runs.txt");
    let named = project.saga(&["go", "--saga", "ship"]);

    assert_eq!((stop.code, stop.text.lines().next()), (0, Some("Ship: paused at step 1 of 1")));
    assert_eq!(bare.code, 0, "{}", bare.text);
    has(&bare.text, "Ship: paused at step 1 of 1\n");
    has(&bare.text, "hint: saga go --saga ship takes it up again where it stopped\n");
    assert_eq!(session.code, 0, "{}", session.text);
    assert_eq!((runs_after_bare, runs_after_session), (0, 0));
    assert_eq!(named.code, 0, "{}", named.text);
    assert_eq!(project.lines("runs.txt"), 1);
  }

  #[test]
  fn a_paused_saga_reads_paused_and_status_exits_1() {
    let project = shipping(&[("First", PASS)]);
    project.saga(&["stop", "--saga", "ship"]);

    let status = project.saga(&["status"]);

    assert_eq!(project.state("ship"), "paused");
    assert_eq!(status.code, 1, "{}", status.text);
    assert!(status.text.ends_with("next: tell the user the saga is paused, then stop\n"), "{}", status.text);
  }

  #[test]
  fn pausing_twice_changes_nothing() {
    let project = shipping(&[("First", PASS)]);
    let first = project.saga(&["stop"]);

    let second = project.saga(&["stop"]);

    assert_eq!((second.code, second.text), (0, first.text));
  }

  #[test]
  fn a_pause_during_a_gate_returns_at_once_and_lets_it_finish() {
    let project = shipping(&[("Review it", REVIEW), ("After", r#"{ gate = "command_succeed", run = "touch ran" }"#)]);
    project.write("slow", "");
    let child = project.spawn(&["go"]);
    assert!(eventually(|| project.root.join("reviewing").exists()));

    let stop = finished(project.spawn(&["stop"]));
    let during = project.status("ship");
    let state_during = project.state("ship");
    project.remove("slow");
    let go = finished(child);

    assert_eq!(stop.code, 0, "{}", stop.text);
    has(&stop.text, "Ship: pauses once the review of step 1 finishes\n");
    has(&during, "running: review (pauses after it)\n");
    assert_eq!(state_during, "running");
    assert_eq!(go.code, 0, "{}", go.text);
    has(&go.text, "passed step 1");
    assert_eq!(project.state("ship"), "paused");
    assert!(!project.root.join("ran").exists());
  }

  #[test]
  fn lifting_a_pause_shows_the_stop_under_it_rather_than_answering_it() {
    let project = shipping(&[("First", r#"{ gate = "command_succeed", run = "echo run >> runs.txt; test -f ok" }"#)]);
    project.saga(&["go"]);
    project.saga(&["stop"]);

    let go = project.saga(&["go", "--saga", "ship"]);

    assert_eq!(go.code, 2, "{}", go.text);
    has(&go.text, "Ship: stopped at step 1 of 1, for the agent\nstop: check failed: ");
    assert_eq!(project.lines("runs.txt"), 1);
  }

  #[test]
  fn a_saga_that_cannot_pause_says_why() {
    let project = Project::new();
    project.start("ship", &saga_of("Ship", &[("Show it", USER)]));
    let waiting = project.saga(&["stop"]);
    project.saga(&["accept"]);
    project.saga(&["go"]);
    let complete = project.saga(&["stop"]);
    project.start("dock", &saga_of("Dock", &[("Show it", USER)]));
    let several = project.saga(&["stop"]);

    assert_eq!((waiting.code, complete.code, several.code), (2, 2, 2));
    has(&waiting.text, "ship already waits for the user\n");
    has(&complete.text, "ship is complete\n");
    has(&several.text, "several sagas are started: name one with --saga\n");
  }
}

mod stopped_by_the_user {
  use super::*;

  const FAILS: &str = r#"{ gate = "command_succeed", run = "echo run >> runs.txt; test -f ok" }"#;

  fn held(steps: &[(&str, &str)]) -> Project {
    let project = shipping(steps);
    let stop = project.saga(&["stop", "--hold"]);
    assert_eq!((stop.code, stop.text.lines().next()), (0, Some("Ship: stopped by the user at step 1 of 1")), "{}", stop.text);
    project
  }

  #[test]
  fn an_agent_s_go_starts_nothing_and_lifts_nothing() {
    let project = held(&[("First", FAILS)]);

    for go in [&["go", "--saga", "ship"][..], &["go"], &["go", "--saga", "ship", "--carry-on"]] {
      let go = project.saga(go);
      assert_eq!(go.code, 0, "{}", go.text);
      has(&go.text, "Ship: stopped by the user at step 1 of 1\n");
      has(&go.text, "hint: only the user lets it go on, in the window; saga go starts nothing until then\n");
      assert!(go.text.ends_with("next: stop, and wait for the user\n"), "{}", go.text);
    }
    let status = project.saga(&["status"]);

    assert_eq!((status.code, project.state("ship").as_str(), project.lines("runs.txt")), (3, "held", 0));
  }

  #[test]
  fn a_running_review_finishes_before_the_saga_stops() {
    let project = shipping(&[("Review it", REVIEW), ("After", r#"{ gate = "command_succeed", run = "touch ran" }"#)]);
    project.write("slow", "");
    let child = project.spawn(&["go"]);
    assert!(eventually(|| project.root.join("reviewing").exists()));

    let stop = project.saga(&["stop", "--hold"]);
    let during = project.status("ship");
    project.remove("slow");
    let go = finished(child);

    has(&stop.text, "Ship: stops once the review of step 1 finishes\n");
    has(&during, "running: review (stops after it, by the user)\n");
    has(&go.text, "passed step 1");
    has(&go.text, "Ship: stopped by the user at step 2 of 2\n");
    assert!(!project.root.join("ran").exists());
  }

  #[test]
  fn resuming_wakes_the_agent_with_the_stop_it_was_told_of_before() {
    let project = shipping(&[("First", FAILS)]);
    let told = finished(project.spawn(&["go", "--session", "s1"]));
    project.saga(&["stop", "--hold"]);
    let driver = project.spawn(&["go", "--session", "s1"]);
    assert!(eventually(|| driver.stdout.text().contains("waiting for the user\n")), "{}", driver.stdout.text());

    let resume = project.saga(&["resume"]);
    let woken = finished(driver);

    assert_eq!((told.code, resume.text.as_str()), (2, "Ship: goes on from step 1 of 1\n"));
    assert_eq!(woken.code, 2, "{}", woken.text);
    has(&woken.text, "Ship: stopped at step 1 of 1, for the agent\nstop: check failed: ");
    assert_eq!(project.lines("runs.txt"), 1);
  }

  #[test]
  fn resuming_with_nobody_waiting_says_so_and_lifts_a_pause_too() {
    let project = held(&[("First", PASS)]);
    let resume = project.saga(&["resume"]);
    let again = project.saga(&["resume"]);
    project.saga(&["stop"]);
    let paused = project.saga(&["resume", "--saga", "ship"]);

    let said = "Ship: goes on from step 1 of 1\nno agent is waiting to go on: tell yours to run saga go\n";
    assert_eq!((resume.code, resume.text.as_str(), paused.text.as_str()), (0, said, said));
    assert_eq!(again.code, 2);
    has(&again.text, "ship is not stopped\n");
    assert_eq!(project.saga(&["go"]).code, 0);
  }

  #[test]
  fn resuming_during_a_gate_takes_the_stop_back() {
    let project = shipping(&[("Review it", REVIEW), ("After", r#"{ gate = "command_succeed", run = "touch ran" }"#)]);
    project.write("slow", "");
    let child = project.spawn(&["go"]);
    assert!(eventually(|| project.root.join("reviewing").exists()));
    project.saga(&["stop", "--hold"]);

    let resume = project.saga(&["resume"]);
    let during = project.status("ship");
    project.remove("slow");
    let go = finished(child);

    assert_eq!((resume.code, resume.text.lines().next()), (0, Some("Ship: goes on from step 1 of 2")), "{}", resume.text);
    has(&during, "running: review\n");
    has(&go.text, "Ship: complete\n");
    assert!(project.root.join("ran").exists());
  }

  #[test]
  fn the_time_of_the_stop_is_told_as_the_last_work_and_as_its_end() {
    let project = held(&[("First", PASS)]);

    let worked = project.saga(&["status", "--worked"]);

    let (at, until) = worked.text.strip_prefix("ship worked ").and_then(|times| times.trim_end().split_once(" until ")).unwrap_or_default();
    assert!(worked.code == 0 && at == until && at.parse::<u64>().is_ok_and(|at| at > 0), "{}", worked.text);
  }
}

mod a_pause_point {
  use super::*;

  const RAN: &str = r#"{ gate = "command_succeed", run = "echo run >> runs.txt" }"#;
  const TAKEN: &str = "the user set the pause point; only they change it, in the window\n";

  // One entry of the saga file: a label begins a chapter, and an entry without one belongs to the chapter before it.
  fn entry(id: &str, label: Option<&str>, more: &str, check: &str) -> String {
    let label = label.map_or(String::new(), |label| format!("label = \"{}\"\n", label));
    format!("\n[[step]]\nid = \"{}\"\n{}{}prompt = \"Work {}\"\ncheck = {}\n", id, label, more, id, check)
  }

  fn plain(id: &str, label: &str) -> String {
    entry(id, Some(label), "", RAN)
  }

  fn text(entries: &[String]) -> String {
    format!("version = 1\nname = \"Ship\"\n{}", entries.concat())
  }

  fn started(entries: &[String]) -> Project {
    let project = Project::new();
    project.start("ship", &text(entries));
    project
  }

  // Chapter 1 holds steps 1 and 2, chapter 2 step 3 and chapter 3 step 4.
  fn three() -> Vec<String> {
    vec![plain("build", "Build"), entry("prove", None, "", RAN), plain("dock", "Dock"), plain("sail", "Sail")]
  }

  fn after(project: &Project, chapter: &str) -> Run {
    project.saga(&["stop", "--saga", "ship", "--after", chapter])
  }

  fn by_user(project: &Project, chapter: &str) -> Run {
    project.saga(&["stop", "--hold", "--saga", "ship", "--after", chapter])
  }

  fn edited(project: &Project, entries: &[String]) {
    project.write("sagas/ship.toml", &text(entries));
  }

  fn events(project: &Project) -> Vec<String> {
    let history = fs::read_to_string(project.root.join(".saga/history/ship.log")).unwrap_or_default();
    history.lines().filter_map(|line| line.splitn(4, ' ').nth(3)).map(String::from).collect()
  }

  fn points(project: &Project) -> Vec<String> {
    events(project).into_iter().filter(|event| event.starts_with("Pause point ")).collect()
  }

  fn stands(project: &Project, state: &str, runs: usize) {
    assert_eq!((project.state("ship").as_str(), project.lines("runs.txt")), (state, runs), "{}", project.status("ship"));
  }

  #[test]
  fn the_saga_pauses_behind_the_last_step_of_the_chapter_and_goes_on_when_named() {
    let project = started(&three());

    let set = after(&project, "1");
    let status = project.status("ship");
    let steps = project.saga(&["status", "--steps"]);
    let go = project.saga(&["go"]);

    assert_eq!((set.code, set.text.as_str()), (0, "Ship: pauses after chapter 1, step 2: Build\n"));
    has(&status, "pause point: after chapter 1, step 2\nprompt: Work build\n");
    assert_eq!(steps.text.matches("    pauses\n").count(), 1);
    has(&steps.text, "    pauses\n  active  1. Work build\n");
    assert_eq!(go.code, 0, "{}", go.text);
    has(&go.text, "Ship: paused at step 3 of 4\n");
    lacks(&go.text, "pause point: ");
    stands(&project, "paused", 2);

    let bare = project.saga(&["go"]);
    stands(&project, "paused", 2);
    let named = project.saga(&["go", "--saga", "ship"]);

    has(&bare.text, "Ship: paused at step 3 of 4\n");
    has(&named.text, "Ship: complete\n");
    stands(&project, "complete", 4);
  }

  #[test]
  fn it_pauses_one_run_of_the_stop_hook_too() {
    let project = started(&three());
    after(&project, "2");

    let session = finished(project.spawn(&["go", "--session", "s1"]));

    assert_eq!(session.code, 0, "{}", session.text);
    stands(&project, "paused", 3);
  }

  #[test]
  fn the_user_s_point_ends_in_their_own_stop_and_no_agent_changes_it() {
    let project = started(&three());

    let set = by_user(&project, "1");
    let refused = [after(&project, "2"), after(&project, "none")];
    let go = project.saga(&["go"]);
    let agent = project.saga(&["go", "--saga", "ship"]);
    stands(&project, "held", 2);
    project.saga(&["resume"]);
    project.saga(&["go"]);

    assert_eq!((set.code, set.text.as_str()), (0, "Ship: pauses after chapter 1, step 2: Build\n"));
    for refused in refused {
      assert_eq!(refused.code, 2, "{}", refused.text);
      has(&refused.text, TAKEN);
    }
    has(&go.text, "Ship: stopped by the user at step 3 of 4\n");
    has(&agent.text, "Ship: stopped by the user at step 3 of 4\n");
    stands(&project, "complete", 4);
  }

  #[test]
  fn the_user_moves_and_takes_away_a_point_whoever_set_it() {
    let project = started(&three());
    after(&project, "1");

    let moved = by_user(&project, "2");
    let taken = by_user(&project, "none");
    let again = by_user(&project, "none");
    project.saga(&["go"]);

    assert_eq!(moved.text, "Ship: pauses after chapter 2, step 3: Dock\n");
    for none in [taken, again] {
      assert_eq!((none.code, none.text.as_str()), (0, "Ship: no pause point\n"));
    }
    stands(&project, "complete", 4);
    assert_eq!(points(&project), ["Pause point after chapter 1, step 2: Build", "Pause point after chapter 2, step 3: Dock", "Pause point taken away"]);
  }

  #[test]
  fn an_agent_moves_and_takes_away_its_own_point() {
    let project = started(&three());
    after(&project, "1");

    let moved = after(&project, "2");
    let taken = after(&project, "none");
    let go = project.saga(&["go"]);

    assert_eq!((moved.code, moved.text.as_str()), (0, "Ship: pauses after chapter 2, step 3: Dock\n"));
    assert_eq!((taken.code, taken.text.as_str()), (0, "Ship: no pause point\n"));
    has(&go.text, "Ship: complete\n");
    stands(&project, "complete", 4);
    assert_eq!(points(&project), ["Pause point after chapter 1, step 2: Build", "Pause point after chapter 2, step 3: Dock", "Pause point taken away"]);
  }

  #[test]
  fn the_history_names_the_point_as_it_is_set_and_reached() {
    let project = started(&three());
    after(&project, "1");
    after(&project, "1");
    project.saga(&["go"]);

    let said: Vec<String> = events(&project).into_iter().filter(|event| !event.starts_with("Run ended")).collect();

    let wanted = [
      "Pause point after chapter 1, step 2: Build",
      "Step 1 passed: Work build",
      "Step 2 passed: Work prove",
      "Chapter 1 passed: Build",
      "Pause point reached after chapter 1, step 2: Build",
      "Paused at step 3",
    ];
    assert_eq!(said, wanted);

    let held = started(&three());
    by_user(&held, "1");
    held.saga(&["go"]);
    assert_eq!(events(&held).last().map(String::as_str), Some("Stopped by the user at step 3"));
  }

  #[test]
  fn an_accept_that_ends_the_chapter_reaches_the_point() {
    let project = started(&[entry("show", Some("Show"), "", USER), plain("dock", "Dock")]);
    project.saga(&["go"]);

    let set = after(&project, "1");
    project.saga(&["accept"]);
    let go = project.saga(&["go", "--saga", "ship", "--carry-on"]);

    assert_eq!(set.code, 0, "{}", set.text);
    has(&go.text, "Ship: paused at step 2 of 2\n");
    stands(&project, "paused", 0);
    assert_eq!(points(&project)[1..], ["Pause point reached after chapter 1, step 1: Show"]);
    assert_eq!(events(&project).iter().filter(|event| *event == "Paused at step 2").count(), 1);
  }

  #[test]
  fn a_chapter_that_isn_t_there_or_has_passed_and_a_complete_saga_are_refused() {
    let project = started(&three());
    for chapter in ["0", "9", "two"] {
      let refused = after(&project, chapter);
      assert_eq!(refused.code, 2, "{}", refused.text);
      has(&refused.text, &format!("ship holds no chapter {}\n", chapter));
    }
    after(&project, "1");
    project.saga(&["go"]);
    let passed = after(&project, "1");
    project.saga(&["go", "--saga", "ship"]);
    let complete = after(&project, "3");

    assert_eq!((passed.code, complete.code), (2, 2));
    has(&passed.text, "chapter 1 of ship has passed\n");
    has(&complete.text, "ship is complete\n");
    assert_eq!(project.saga(&["stop", "--after"]).code, 2);
  }

  #[test]
  fn a_chosen_chapter_that_is_skipped_pauses_in_the_same_place() {
    let project = started(&[plain("build", "Build"), entry("dock", Some("Dock"), "when = \"true\"\n", RAN), plain("sail", "Sail")]);
    after(&project, "2");

    let go = project.saga(&["go"]);

    has(&go.text, "Ship: paused at step 3 of 3\n");
    stands(&project, "paused", 1);
    has(&events(&project).join("\n"), "Chapter 2 skipped: Dock\nPause point reached after chapter 2, step 2: Dock\nPaused at step 3");
  }

  #[test]
  fn a_chosen_chapter_taken_out_pauses_behind_the_last_one_left_before_it() {
    let project = started(&[entry("build", Some("Build"), "", NEEDS_OK), plain("dock", "Dock"), plain("sail", "Sail"), plain("land", "Land")]);
    after(&project, "3");
    edited(&project, &[entry("build", Some("Build"), "", NEEDS_OK), plain("dock", "Dock"), plain("land", "Land")]);
    project.write("ok", "");

    let go = project.saga(&["go"]);

    has(&go.text, "Ship: paused at step 3 of 3\n");
    stands(&project, "paused", 1);
    assert_eq!(points(&project)[..2], ["Pause point after chapter 3, step 3: Sail", "Pause point after chapter 2, step 2: Dock"]);
  }

  #[test]
  fn it_pauses_before_what_comes_next_when_the_running_chapter_goes_too() {
    let project = started(&[plain("first", "First"), entry("build", Some("Build"), "", NEEDS_OK), plain("dock", "Dock"), plain("sail", "Sail")]);
    project.saga(&["go"]);
    after(&project, "3");
    edited(&project, &[plain("first", "First"), plain("sail", "Sail")]);

    let go = project.saga(&["go"]);

    has(&go.text, "Ship: paused at step 2 of 2\n");
    stands(&project, "paused", 1);
  }

  #[test]
  fn it_pauses_before_what_comes_next_when_no_chapter_up_to_the_point_is_left() {
    let project = started(&[entry("build", Some("Build"), "", NEEDS_OK), plain("dock", "Dock"), plain("sail", "Sail")]);
    project.saga(&["go"]);
    after(&project, "2");
    edited(&project, &[plain("sail", "Sail")]);

    let go = project.saga(&["go"]);

    has(&go.text, "Ship: paused at step 1 of 1\n");
    stands(&project, "paused", 0);
    assert_eq!(points(&project).last().map(String::as_str), Some("Pause point reached after chapter 2, step 2: Dock"));
  }

  #[test]
  fn a_named_go_that_takes_such_an_edit_pauses_first_and_goes_on_the_next_time() {
    let project = started(&[entry("build", Some("Build"), "", NEEDS_OK), plain("dock", "Dock"), plain("sail", "Sail")]);
    project.saga(&["go"]);
    after(&project, "2");
    edited(&project, &[plain("sail", "Sail")]);

    let first = project.saga(&["go", "--saga", "ship"]);
    has(&first.text, "Ship: paused at step 1 of 1\n");
    stands(&project, "paused", 0);

    has(&project.saga(&["go", "--saga", "ship"]).text, "Ship: complete\n");
    stands(&project, "complete", 1);
  }

  #[test]
  fn a_session_that_takes_the_saga_over_with_such_an_edit_pauses_first() {
    let project = started(&[entry("build", Some("Build"), "", NEEDS_OK), plain("dock", "Dock"), plain("sail", "Sail")]);
    project.saga(&["go"]);
    after(&project, "2");
    edited(&project, &[plain("sail", "Sail")]);

    let first = finished(project.spawn(&["go", "--saga", "ship", "--session", "s2"]));

    has(&first.text, "Ship: paused at step 1 of 1\n");
    stands(&project, "paused", 0);
  }

  #[test]
  fn an_edit_that_reaches_the_point_and_ends_the_saga_says_both() {
    let project = started(&[plain("first", "First"), entry("build", Some("Build"), "", NEEDS_OK)]);
    project.saga(&["go"]);
    after(&project, "2");
    edited(&project, &[plain("first", "First")]);

    project.saga(&["go"]);

    stands(&project, "complete", 1);
    has(&events(&project).join("\n"), "Pause point reached after chapter 1, step 1: First\nSaga complete");
  }

  #[test]
  fn an_edit_that_leaves_a_question_behind_the_point_never_offers_it() {
    let project = started(&[entry("build", Some("Build"), "", NEEDS_OK), plain("dock", "Dock"), entry("show", Some("Show"), "", USER), plain("sail", "Sail")]);
    project.saga(&["go"]);
    by_user(&project, "2");
    edited(&project, &[entry("show", Some("Show"), "", USER), plain("sail", "Sail")]);

    let status = project.status("ship");
    let accept = project.saga(&["accept"]);

    has(&status, "Ship: stopped by the user at step 1 of 2\n");
    assert_eq!(accept.code, 2);
    has(&accept.text, "saga: nothing waits for the user\n");
    stands(&project, "held", 0);
  }

  #[test]
  fn a_point_an_edit_reaches_in_a_paused_saga_names_the_stop_that_follows() {
    let project = started(&[entry("build", Some("Build"), "", NEEDS_OK), plain("dock", "Dock"), plain("sail", "Sail")]);
    project.saga(&["go"]);
    project.saga(&["stop"]);
    by_user(&project, "2");
    edited(&project, &[plain("sail", "Sail")]);

    project.saga(&["go"]);

    stands(&project, "held", 0);
    has(&events(&project).join("\n"), "Pause point reached after chapter 2, step 2: Dock\nStopped by the user at step 1");
  }

  #[test]
  fn an_edit_moves_the_point_with_its_chapter() {
    let project = started(&three());
    by_user(&project, "2");
    let mut entries = three();
    entries.insert(2, plain("paint", "Paint"));
    entries.insert(4, entry("moor", None, "", RAN));
    edited(&project, &entries);

    let go = project.saga(&["go"]);

    has(&go.text, "Ship: stopped by the user at step 6 of 6\n");
    stands(&project, "held", 5);
    let wanted = ["Pause point after chapter 2, step 3: Dock", "Pause point after chapter 3, step 5: Dock", "Pause point reached after chapter 3, step 5: Dock"];
    assert_eq!(points(&project), wanted);
  }

  #[test]
  fn a_chosen_chapter_an_edit_moves_to_the_end_ends_with_the_saga() {
    let project = started(&[entry("build", Some("Build"), "", NEEDS_OK), plain("dock", "Dock"), plain("sail", "Sail")]);
    after(&project, "2");
    edited(&project, &[entry("build", Some("Build"), "", NEEDS_OK), plain("sail", "Sail"), plain("dock", "Dock")]);
    project.write("ok", "");

    let go = project.saga(&["go"]);

    has(&go.text, "Ship: complete\n");
    stands(&project, "complete", 2);
  }

  #[test]
  fn a_point_on_the_last_chapter_ends_with_the_saga() {
    let project = started(&three());
    after(&project, "3");

    let go = project.saga(&["go"]);

    has(&go.text, "Ship: complete\n");
    stands(&project, "complete", 4);
    assert_eq!(events(&project).last().map(String::as_str), Some("Saga complete"));
    assert_eq!(points(&project)[1..], ["Pause point reached after chapter 3, step 4: Sail"]);
  }

  #[test]
  fn a_saga_that_goes_on_past_a_question_waits_at_it_once_the_point_is_reached() {
    let entries = [entry("show", Some("Show"), "", USER), entry("docs", Some("Docs"), "needs = []\n", RAN), entry("more", Some("More"), "needs = []\n", RAN)];
    let project = started(&entries);
    after(&project, "2");

    let go = project.saga(&["go"]);

    has(&go.text, "Ship: stopped at step 1 of 3, for the user\n");
    has(&go.text, "pause point: after chapter 2, step 2\n");
    stands(&project, "user", 1);

    project.saga(&["accept"]);
    let on = project.saga(&["go"]);

    has(&on.text, "Ship: paused at step 3 of 3\n");
    stands(&project, "paused", 1);
  }

  #[test]
  fn a_question_with_the_point_behind_it_is_not_gone_on_past() {
    let project = started(&[entry("show", Some("Show"), "", USER), entry("docs", Some("Docs"), "needs = []\n", RAN)]);
    by_user(&project, "1");

    let go = project.saga(&["go"]);

    has(&go.text, "Ship: stopped at step 1 of 2, for the user\n");
    stands(&project, "user", 0);
  }

  #[test]
  fn a_point_set_while_a_gate_runs_or_the_saga_is_paused_holds() {
    let project = started(&[entry("review", Some("Review"), "", REVIEW), plain("dock", "Dock")]);
    project.write("slow", "");
    let child = project.spawn(&["go"]);
    assert!(eventually(|| project.root.join("reviewing").exists()));
    let during = finished(project.spawn(&["stop", "--after", "1"]));
    project.remove("slow");
    let go = finished(child);

    assert_eq!((during.code, during.text.as_str()), (0, "Ship: pauses after chapter 1, step 1: Review\n"));
    has(&go.text, "Ship: paused at step 2 of 2\n");
    stands(&project, "paused", 0);

    let paused = started(&three());
    paused.saga(&["stop"]);
    after(&paused, "2");
    stands(&paused, "paused", 0);
    paused.saga(&["go", "--saga", "ship"]);
    stands(&paused, "paused", 3);
  }
}

mod put_off {
  use super::*;

  const MEND: &str = "version = 1\nname = \"Mend\"\n\n[[step]]\nprompt = \"Prove it\"\ncheck = { gate = \"command_succeed\", run = \"test -f proven && echo proven >> runs.txt\" }\n\n[[step]]\nprompt = \"Mend it\"\ncheck = { gate = \"command_succeed\", run = \"test -f mended && echo mended >> runs.txt\" }\n";

  /// A step that passes once the file `<id>-ok` is there, and writes its id to runs.txt each time it does.
  fn entry(id: &str, needs: &str) -> String {
    let run = format!("test -f {id}-ok && echo {id} >> runs.txt");
    format!("\n[[step]]\nid = \"{id}\"\n{needs}prompt = \"Work {id}\"\ncheck = {{ gate = \"command_succeed\", run = \"{run}\" }}\n")
  }

  fn question(id: &str) -> String {
    format!("\n[[step]]\nid = \"{id}\"\nprompt = \"Work {id}\"\ncheck = {USER}\n")
  }

  fn order(project: &Project, entries: &[String]) {
    project.write("sagas/ship.toml", &format!("version = 1\nname = \"Ship\"\n{}", entries.concat()));
  }

  fn started(entries: &[String]) -> Project {
    let project = Project::new();
    project.write("a-ok", "");
    project.start("ship", &format!("version = 1\nname = \"Ship\"\n{}", entries.concat()));
    project.saga(&["go"]);
    project
  }

  fn finish(project: &Project, id: &str) -> String {
    project.write(&format!("{id}-ok"), "");
    project.saga(&["go"]).text
  }

  fn runs(project: &Project) -> String {
    fs::read_to_string(project.root.join("runs.txt")).unwrap_or_default()
  }

  fn steps(project: &Project) -> String {
    project.saga(&["status", "--steps", "--saga", "ship"]).text
  }

  #[test]
  fn work_put_before_a_chapter_that_has_only_begun_goes_first() {
    let project = started(&[entry("a", ""), entry("b", "")]);
    order(&project, &[entry("a", ""), entry("n", ""), entry("b", "")]);

    let linted = project.saga(&["lint", "ship"]);
    let gone = project.saga(&["go"]);

    assert_eq!(linted.code, 0, "{}", linted.text);
    has(&gone.text, "Ship: stopped at step 2 of 3");
    has(&steps(&project), "  passed  1. Work a\n  active  2. Work n\n");
    let log = fs::read_to_string(project.root.join(".saga/history/ship.log")).unwrap();
    assert_eq!(log.matches("Went on to step 2 while step 3 waits its turn").count(), 1, "{log}");

    has(&finish(&project, "n"), "Ship: stopped at step 3 of 3");
    has(&finish(&project, "b"), "Ship: complete");
    assert_eq!(runs(&project), "a\nn\nb\n");
  }

  /// A saga whose second chapter `b` has passed a step, and stands at the second fix of its rejected review.
  fn inside_a_fix() -> (Project, String) {
    let project = Project::new();
    project.write("chapters/mend.toml", MEND);
    let review = "\n[[step]]\nprompt = \"Review b\"\ncheck = { gate = \"agent_review\" }\non_dirty = \"mend\"\n";
    project.write("chapters/part.toml", &format!("version = 1\nname = \"Part\"\n{}{review}", entry("built", "").replace("id = \"built\"\n", "")));
    let part = String::from("\n[[step]]\nid = \"b\"\nsaga = \"part\"\n");
    project.write("a-ok", "");
    project.write("built-ok", "");
    project.rejects(&["it is slow"]);
    project.start("ship", &format!("version = 1\nname = \"Ship\"\n{}{part}", entry("a", "")));
    project.saga(&["go"]);
    project.write("proven", "");
    has(&project.saga(&["go"]).text, "Ship: stopped at step 3 of 3, fix 2 of 2, round 2");
    (project, part)
  }

  #[test]
  fn a_chapter_put_behind_other_work_inside_a_fix_keeps_its_steps_its_findings_and_its_fix() {
    let (project, part) = inside_a_fix();
    order(&project, &[entry("a", ""), entry("n", ""), entry("m", ""), part]);

    has(&project.saga(&["go"]).text, "Ship: stopped at step 2 of 5");
    let waiting = steps(&project);
    has(&waiting, "  passed  4. Work built\n  locked  5. Review b\n");
    has(&waiting, "it is slow");
    has(&finish(&project, "n"), "Ship: stopped at step 3 of 5");
    let back = finish(&project, "m");

    has(&back, "Ship: stopped at step 5 of 5, fix 2 of 2, round 2");
    has(&back, "it is slow");
    project.remove("answer");
    project.write("mended", "");
    has(&project.saga(&["go"]).text, "Ship: complete");
    assert_eq!(runs(&project), "a\nbuilt\nproven\nn\nm\nmended\n");
  }

  #[test]
  fn the_step_list_shows_the_fix_a_chapter_goes_on_at() {
    let (project, part) = inside_a_fix();
    order(&project, &[entry("a", ""), entry("n", ""), part]);
    project.saga(&["go"]);

    has(&steps(&project), "it is slow (rule: it works)\n      done     Prove it\n      stopped  Mend it\n");
  }

  #[test]
  fn a_chapter_put_back_in_front_goes_on_where_it_stood() {
    let entries = [entry("a", ""), entry("b", "")];
    let project = started(&entries);
    order(&project, &[entry("a", ""), entry("n", ""), entry("b", "")]);
    has(&project.saga(&["go"]).text, "Ship: stopped at step 2 of 3");
    has(&steps(&project), "  active  2. Work n\n");
    order(&project, &[entries.concat(), entry("n", "")]);

    has(&project.saga(&["go"]).text, "Ship: stopped at step 2 of 3");
    has(&steps(&project), "  active  2. Work b\n");
    has(&finish(&project, "b"), "Ship: stopped at step 3 of 3");
    has(&finish(&project, "n"), "Ship: complete");
    assert_eq!(runs(&project), "a\nb\nn\n");
  }

  #[test]
  fn a_question_stays_open_while_work_put_before_it_goes_first() {
    let project = started(&[entry("a", ""), question("q")]);
    let id = project.id("ship");
    order(&project, &[entry("a", ""), entry("n", ""), entry("m", ""), question("q")]);

    let gone = project.saga(&["go"]).text;

    has(&gone, "Ship: stopped at step 2 of 4");
    has(&gone, &format!("meanwhile: step 4 waits for the user: Work q ({id})"));
    has(&finish(&project, "n"), "Ship: stopped at step 3 of 4");
    has(&project.saga(&["accept", "--id", &id]).text, "accepted step 4, taken up once this chapter ends");
    has(&finish(&project, "m"), "Ship: complete");
    assert_eq!(runs(&project), "a\nn\nm\n");
  }

  #[test]
  fn past_a_question_only_work_that_needs_nothing_from_it_goes_before_the_chapter_under_way() {
    let free = "needs = []\n";
    let project = started(&[question("q"), entry("b", free)]);
    order(&project, &[question("q"), entry("w", ""), entry("n", free), entry("b", free)]);

    has(&project.saga(&["go"]).text, "Ship: stopped at step 3 of 4");
    has(&finish(&project, "n"), "Ship: stopped at step 4 of 4");
    has(&finish(&project, "b"), "Ship: stopped at step 1 of 4, for the user");
    assert_eq!(runs(&project), "n\nb\n");
  }

  #[test]
  fn a_review_that_runs_while_work_is_put_before_it_still_counts() {
    let review = String::from("\n[[step]]\nid = \"r\"\nprompt = \"Work r\"\ncheck = { gate = \"agent_review\" }\n");
    let project = Project::new();
    project.start("ship", &format!("version = 1\nname = \"Ship\"\n{review}{}", entry("z", "")));
    project.write("slow", "");
    let child = project.spawn(&["go"]);
    assert!(eventually(|| project.root.join("reviewing").exists()));
    order(&project, &[entry("n", ""), review.clone(), entry("z", "")]);
    project.rejects(&["it is slow"]);
    project.remove("slow");
    finished(child);

    has(&project.saga(&["go"]).text, "Ship: stopped at step 1 of 3");
    let back = finish(&project, "n");

    has(&back, "Ship: stopped at step 2 of 3");
    has(&back, "it is slow");
    assert_eq!(project.lines("reviews.txt"), 1);
  }
}

mod past_a_question {
  use super::*;

  const RAN: &str = r#"{ gate = "command_succeed", run = "echo $SAGA_CHECK >> runs.txt" }"#;

  fn entry(id: &str, needs: Option<&str>, check: &str) -> String {
    let needs = needs.map_or(String::new(), |needs| format!("needs = [{}]\n", needs));
    format!("\n[[step]]\nid = \"{}\"\n{}prompt = \"Work {}\"\ncheck = {}\n", id, needs, id, check)
  }

  fn started(entries: &[String]) -> Project {
    let project = Project::new();
    project.start("ship", &format!("version = 1\nname = \"Ship\"\n{}", entries.concat()));
    project
  }

  fn asked(project: &Project) -> String {
    let text = project.status("ship");
    let line = text.lines().find(|line| line.starts_with("meanwhile: ")).unwrap_or_else(|| panic!("no question in {}", text));
    String::from(line.rsplit_once('(').unwrap().1.trim_end_matches(')'))
  }

  // How often the history says that step 1 waits for the user, each of which rings in the window.
  fn questions(project: &Project) -> usize {
    let history = fs::read_to_string(project.root.join(".saga/history/ship.log")).unwrap();
    history.matches("Step 1 waits for the user").count()
  }

  #[test]
  fn a_chapter_that_writes_no_needs_waits_behind_the_question() {
    let project = started(&[entry("show", None, USER), entry("next", None, RAN), entry("told", Some("\"next\""), RAN)]);

    let go = project.saga(&["go"]);

    assert_eq!((go.code, project.state("ship").as_str(), project.lines("runs.txt")), (0, "user", 0), "{}", go.text);
    has(&go.text, "Ship: stopped at step 1 of 3, for the user\n");
  }

  #[test]
  fn a_chapter_whose_needs_have_passed_goes_on_and_the_question_stays_open() {
    let project = started(&[entry("show", None, USER), entry("next", None, RAN), entry("docs", Some(""), NEEDS_OK)]);

    let go = project.saga(&["go"]);
    let asked = asked(&project);
    let steps = project.saga(&["status", "--steps"]);

    has(&go.text, "Ship: stopped at step 3 of 3, for the agent\n");
    has(&go.text, &format!("meanwhile: step 1 waits for the user: Work show ({})\n", asked));
    assert_eq!(project.state("ship"), "agent");
    has(&steps.text, "  waiting 1. Work show\n  locked  2. Work next\n");
    has(&steps.text, "  active  3. Work docs\n");
    let history = fs::read_to_string(project.root.join(".saga/history/ship.log")).unwrap();
    has(&history, "Went on to step 3 while step 1 waits for the user");
  }

  #[test]
  fn an_accept_is_taken_up_once_the_chapter_that_went_on_ends() {
    let project = started(&[entry("show", None, USER), entry("next", None, RAN), entry("docs", Some(""), NEEDS_OK)]);
    project.saga(&["go"]);

    let accept = project.saga(&["accept", "--id", &asked(&project)]);
    let during = project.status("ship");
    let again = project.saga(&["accept"]);
    project.write("ok", "");
    let go = project.saga(&["go"]);

    has(&accept.text, "accepted step 1, taken up once this chapter ends\n");
    has(&during, "stopped at step 3 of 3, for the agent\n");
    has(&during, "meanwhile: step 1 was accepted, taken up once this chapter ends\n");
    assert_eq!(again.code, 2, "{}", again.text);
    has(&go.text, "Ship: complete\n");
    assert_eq!((project.state("ship").as_str(), project.lines("runs.txt")), ("complete", 1));
  }

  #[test]
  fn a_reject_is_handed_to_the_agent_once_the_chapter_that_went_on_ends() {
    let project = started(&[entry("show", None, USER), entry("next", None, RAN), entry("docs", Some(""), NEEDS_OK)]);
    project.saga(&["go"]);

    let reject = project.saga(&["reject", "--id", &asked(&project), "make it blue"]);
    project.write("ok", "");
    let go = project.saga(&["go"]);

    has(&reject.text, "rejected step 1: make it blue, taken up once this chapter ends\n");
    has(&go.text, "Ship: stopped at step 1 of 3, round 2, for the agent\n");
    has(&go.text, "make it blue");
    assert_eq!(project.lines("runs.txt"), 0);
  }

  #[test]
  fn a_reason_reaches_a_reject_that_still_waits_for_the_chapter_that_went_on() {
    for taken in [false, true] {
      let project = started(&[entry("show", None, USER), entry("next", None, RAN), entry("docs", Some(""), NEEDS_OK)]);
      project.saga(&["go"]);
      let asked = asked(&project);
      project.saga(&["reject", "--id", &asked, "--no-reason"]);
      let hand_over = || {
        project.write("ok", "");
        project.saga(&["go"])
      };
      let taken = taken.then(hand_over);

      let note = project.saga(&["reject", "--id", &asked, "--note", "make it blue"]);
      let go = taken.map_or_else(hand_over, |_| project.saga(&["status", "--saga", "ship"]));

      has(&note.text, "noted on step 1: make it blue\n");
      has(&go.text, "Ship: stopped at step 1 of 3, round 2, for the agent\n");
      has(&go.text, "finding: 1. make it blue\n");
      lacks(&go.text, "in the chat");
    }
  }

  #[test]
  fn a_reason_still_reaches_the_first_of_two_questions_once_the_second_is_answered() {
    let project = started(&[entry("show", None, USER), entry("ask", Some(""), USER), entry("docs", Some(""), RAN)]);
    project.saga(&["go"]);
    let (first, second) = (asked(&project), project.id("ship"));
    assert_ne!(first, second);
    project.saga(&["reject", "--id", &first, "--no-reason"]);
    project.saga(&["accept", "--id", &second]);
    let carried = project.saga(&["go", "--saga", "ship", "--carry-on"]);
    has(&carried.text, "Ship: stopped at step 1 of 3, round 2, for the agent\n");

    let note = project.saga(&["reject", "--id", &first, "--note", "make it blue"]);

    has(&note.text, "noted on step 1: make it blue\n");
    has(&project.saga(&["status", "--saga", "ship"]).text, "finding: 1. make it blue\n");
  }

  #[test]
  fn a_reject_of_the_first_of_two_questions_is_shown_before_it_is_asked_again() {
    for carried in [false, true] {
      let project = started(&[entry("show", None, USER), entry("ask", Some(""), USER), entry("docs", None, RAN)]);
      project.saga(&["go"]);
      let (first, second) = (asked(&project), project.id("ship"));
      project.saga(&["reject", "--id", &first, "make it blue"]);

      let accept = project.saga(&["accept", "--id", &second]);
      let after = project.status("ship");
      let carried = carried.then(|| project.saga(&["go", "--saga", "ship", "--carry-on"]));
      let go = project.saga(&["go"]);
      let asked_once = questions(&project);
      let again = project.saga(&["go"]);

      has(&accept.text, "passed step 2\n");
      assert_eq!((asked_once, questions(&project)), (1, 2));
      let carried = carried.map(|ran| ran.text);
      for shown in [&accept.text, &after, &go.text].into_iter().chain(&carried) {
        has(shown, "Ship: stopped at step 1 of 3, round 2, for the agent\n");
        has(shown, "finding: 1. make it blue\n");
      }
      assert_eq!(go.code, 2, "{}", go.text);
      has(&again.text, "Ship: stopped at step 1 of 3, round 2, for the user\n");
      assert_eq!(project.lines("runs.txt"), 0);
    }
  }

  #[test]
  fn an_accept_of_the_first_of_two_questions_counts_as_soon_as_the_second_is_accepted() {
    let project = started(&[entry("show", None, USER), entry("ask", Some(""), USER), entry("docs", None, RAN)]);
    project.saga(&["go"]);
    let (first, second) = (asked(&project), project.id("ship"));
    project.saga(&["accept", "--id", &first]);

    let accept = project.saga(&["accept", "--id", &second]);

    has(&accept.text, "passed step 2\npassed step 1\nShip: running step 3 of 3\n");
    has(&project.saga(&["status", "--steps"]).text, "  passed  1. Work show\n  passed  2. Work ask\n  active  3. Work docs\n");
    assert_eq!(questions(&project), 1);
    has(&project.saga(&["go"]).text, "Ship: complete\n");
  }

  #[test]
  fn an_unanswered_question_is_asked_again_once_nothing_else_may_go_on() {
    let project = started(&[entry("show", None, USER), entry("docs", Some(""), RAN), entry("more", Some("\"docs\""), RAN), entry("last", Some("\"show\""), RAN)]);

    let go = project.saga(&["go"]);
    let accept = project.saga(&["accept"]);
    let after = project.saga(&["go"]);

    has(&go.text, "Ship: stopped at step 1 of 4, for the user\n");
    assert_eq!((project.lines("runs.txt"), accept.code), (3, 0), "{} {} {}", go.text, accept.text, after.text);
    assert_eq!(project.state("ship"), "complete");
  }

  #[test]
  fn a_second_question_met_on_the_way_stops_the_run() {
    let project = started(&[entry("show", None, USER), entry("ask", Some(""), USER), entry("docs", Some(""), RAN)]);

    let go = project.saga(&["go"]);

    has(&go.text, "Ship: stopped at step 2 of 3, for the user\n");
    has(&go.text, "meanwhile: step 1 waits for the user: ");
    assert_eq!(project.lines("runs.txt"), 0);
  }

  #[test]
  fn a_failed_check_and_a_rejected_review_are_never_gone_on_past() {
    for (check, stop) in [(NEEDS_OK, "stop: check failed: "), (REVIEW, "stop: review rejected\n")] {
      let first = started(&[entry("work", None, check), entry("docs", Some(""), RAN)]);
      let ahead = started(&[entry("show", None, USER), entry("work", Some(""), check), entry("docs", Some(""), RAN)]);
      for (project, step) in [(first, "Ship: stopped at step 1 of 2, "), (ahead, "Ship: stopped at step 2 of 3, ")] {
        project.rejects(&["wrong"]);

        let go = project.saga(&["go"]);

        has(&go.text, step);
        has(&go.text, stop);
        assert_eq!((project.state("ship").as_str(), project.lines("runs.txt")), ("agent", 0), "{}", go.text);
      }
    }
  }

  #[test]
  fn a_stop_by_the_user_holds_the_chapter_that_went_on_too() {
    let project = started(&[entry("show", None, USER), entry("docs", Some(""), NEEDS_OK)]);
    project.saga(&["go"]);
    project.saga(&["stop", "--hold"]);
    project.write("ok", "");

    let go = project.saga(&["go"]);

    has(&go.text, "Ship: stopped by the user at step 2 of 2\n");
  }

  #[test]
  fn an_edit_that_drops_the_question_leaves_the_chapter_that_went_on() {
    let entries = [entry("show", None, USER), entry("docs", Some(""), NEEDS_OK)];
    let project = started(&entries);
    project.saga(&["go"]);
    project.write("sagas/ship.toml", &format!("version = 1\nname = \"Ship\"\n{}", entries[1]));
    project.write("ok", "");

    let go = project.saga(&["go"]);

    assert!(!go.text.contains("meanwhile: "), "{}", go.text);
    assert_eq!(project.state("ship"), "complete", "{}", go.text);
  }
}

// A Mac starts the program at the path it ran from, so there an update has to leave one.
#[cfg(not(target_os = "macos"))]
mod updating {
  use super::*;

  #[test]
  fn a_run_whose_program_was_replaced_still_starts_its_review() {
    let project = shipping(&[("Update it", r#"{ gate = "command_succeed", run = "rm bin/saga" }"#), ("Review it", REVIEW)]);
    let program = project.root.join("bin/saga");
    fs::create_dir_all(program.parent().unwrap()).unwrap();
    // Copied by another process, since a test forking while this one holds the copy open for writing would make starting it fail.
    assert!(Command::new("cp").arg(env!("CARGO_BIN_EXE_saga")).arg(&program).status().unwrap().success());

    let go = Run::from(project.command_of(&program, &["go"]).output().unwrap());

    assert_eq!(go.code, 0, "{}", go.text);
    has(&go.text, "passed step 1\npassed step 2\n");
  }
}

mod the_session_driver {
  use super::*;

  #[test]
  fn a_driver_reports_a_stop_once_and_never_reruns_it() {
    let project = shipping(&[("First", r#"{ gate = "command_succeed", run = "echo run >> runs.txt; test -f ok" }"#)]);

    let first = finished(project.spawn(&["go", "--session", "s1"]));
    let second = finished(project.spawn(&["go", "--session", "s1"]));

    assert_eq!(first.code, 2, "{}", first.text);
    has(&first.text, "Ship: stopped at step 1 of 1, for the agent\n");
    assert_eq!(second.code, 0, "{}", second.text);
    assert_eq!(project.lines("runs.txt"), 1);
  }

  #[test]
  fn of_drivers_started_during_a_check_one_waits_and_none_runs_it_again() {
    let check = r#"{ gate = "command_succeed", run = "echo run >> runs.txt; while test -f slow; do sleep 0.05; done; test -f ok" }"#;
    let project = shipping(&[("First", check)]);
    project.write("slow", "");
    let first = project.spawn(&["go", "--session", "s1"]);
    assert!(eventually(|| project.lines("runs.txt") == 1));

    let mut later = project.spawn(&["go", "--session", "s1"]);
    for _ in 0..2 {
      let before = queued(&project, first.child.id());
      let newer = project.spawn(&["go", "--session", "s1"]);
      assert!(eventually(|| queued(&project, first.child.id()) != before));
      let replaced = finished(std::mem::replace(&mut later, newer));
      assert_eq!((replaced.code, replaced.text.as_str()), (0, ""));
    }
    project.remove("slow");
    let ends = [finished(first), finished(later)];

    has(&ends[0].text, "Ship: stopped at step 1 of 1, for the agent\n");
    assert_eq!(ends.map(|run| run.code), [2, 0]);
    assert_eq!(project.lines("runs.txt"), 1);
  }

  fn queued(project: &Project, running: u32) -> String {
    let root = fs::canonicalize(&project.root).unwrap();
    let owner = project.root.join("state-home/saga").join(root.strip_prefix("/").unwrap()).join("waits/s1.owner");
    let mut text = String::new();
    let another = || {
      fs::read_to_string(&owner).is_ok_and(|owner| {
        text = owner;
        text.split(' ').next() != Some(running.to_string().as_str())
      })
    };
    assert!(eventually(another), "no second driver ever queued");
    text
  }

  #[test]
  fn a_driver_reports_a_stuck_step_once_and_never_tries_it_again() {
    let project = shipping(&[("Review it", REVIEW)]);
    project.escalates("should search match labels");

    let first = finished(project.spawn(&["go", "--session", "s1"]));
    let second = finished(project.spawn(&["go", "--session", "s1"]));

    assert_eq!(first.code, 2, "{}", first.text);
    has(&first.text, "stop: stuck: should search match labels\n");
    assert_eq!((second.code, project.lines("reviews.txt")), (0, 1), "{}", second.text);
  }

  fn waiting(project: &Project) -> Running {
    let running = project.spawn(&["go", "--session", "s1"]);
    assert!(eventually(|| running.stdout.text().contains("waiting for the user\n")), "the driver never waited:\n{}", running.stdout.text());
    running
  }

  #[test]
  fn another_tool_s_press_wakes_the_agent_with_every_saga_it_drives() {
    use std::io::Write;
    let project = shipping(&[("Show it", USER)]);
    project.start("other", &saga_of("Other", &[("Show it", USER)]));
    let child = waiting(&project);
    let root = fs::canonicalize(&project.root).unwrap();
    let presses = project.root.join("state-home/saga").join(root.strip_prefix("/").unwrap()).join("presses.log");

    fs::OpenOptions::new()
      .create(true)
      .append(true)
      .open(presses)
      .unwrap()
      .write_all(b"1\tcanon\ta1\tchanged\tcanon.toml\taccept\tacted\n")
      .unwrap();
    let run = finished(child);

    assert_eq!(run.code, 2, "{}", run.text);
    has(&run.text, "Other: stopped at step 1 of 1, for the user\n");
    has(&run.text, "\n\nShip: stopped at step 1 of 1, for the user\n");
  }

  #[test]
  fn a_reject_wakes_the_agent_with_its_reason() {
    let project = shipping(&[("Show it", USER)]);
    let child = waiting(&project);

    project.saga(&["reject", "the empty state needs a message"]);
    let run = finished(child);

    assert_eq!(run.code, 2, "{}", run.text);
    has(&run.text, "the user rejected step 1: the empty state needs a message\nShip: stopped at step 1 of 1, round 2, for the agent\n");
  }

  #[test]
  fn a_reason_added_to_a_reject_takes_its_place_and_answers_nothing() {
    let project = shipping(&[("Show it", USER)]);
    let asked = project.id("ship");
    project.saga(&["reject", "--id", &asked, "--no-reason"]);

    let note = project.saga(&["reject", "--id", &asked, "--note", "the empty state needs a message"]);
    let status = project.status("ship");

    assert_eq!(note.code, 0, "{}", note.text);
    has(&note.text, "noted on step 1: the empty state needs a message\nShip: stopped at step 1 of 1, round 2, for the agent\n");
    has(&status, "finding: 1. the empty state needs a message\n");
    lacks(&status, "in the chat");
    has(&fs::read_to_string(project.root.join(".saga/history/ship.log")).unwrap(), "Reason added by the user on step 1: the empty state needs a message");
  }

  #[test]
  fn an_agent_already_told_of_a_reject_hears_its_reason_at_its_next_stop_once() {
    let project = shipping(&[("Show it", USER)]);
    let asked = project.id("ship");
    let stop = || finished(project.spawn(&["go", "--session", "s1"]));
    project.saga(&["reject", "--id", &asked, "--no-reason"]);
    let told = [stop(), stop()];

    project.saga(&["reject", "--id", &asked, "--note", "the empty state needs a message"]);
    let noted = [stop(), stop()];

    assert_eq!((told.each_ref().map(|run| run.code), noted.each_ref().map(|run| run.code)), ([2, 0], [2, 0]));
    has(&told[0].text, "the user rejected step 1: the user gave no reason; ask them in the chat what to change\n");
    has(&noted[0].text, "the user rejected step 1: the empty state needs a message\nShip: stopped at step 1 of 1, round 2, for the agent\n");
  }

  #[test]
  fn a_reason_for_a_question_that_was_not_rejected_or_is_asked_again_changes_nothing() {
    let project = shipping(&[("Show it", USER)]);
    let asked = project.id("ship");

    let waiting = project.saga(&["reject", "--id", &asked, "--note", "too soon"]);
    let still = project.id("ship");
    project.saga(&["reject", "--id", &asked, "not yet"]);
    let blank = project.saga(&["reject", "--id", &asked, "--note", " "]);
    let broken = project.saga(&["reject", "--id", &asked, "--note", "two\nlines"]);
    project.saga(&["go"]);
    let again = project.id("ship");
    let late = project.saga(&["reject", "--id", &asked, "--note", "too late"]);

    let closed = format!("rejection {} is no longer open: tell the agent in the chat\n", asked);
    assert_eq!([waiting.code, blank.code, broken.code, late.code], [2; 4], "{}{}", waiting.text, late.text);
    has(&waiting.text, &closed);
    has(&late.text, &closed);
    has(&blank.text, "a reject needs its reason\n");
    has(&broken.text, "a reject reason must be one line with no control characters\n");
    assert_eq!(still, asked);
    assert!(again != asked && project.state("ship") == "user");
    lacks(&project.status("ship"), "too late");
  }

  #[test]
  fn a_note_without_its_reason_answers_nothing() {
    let project = shipping(&[("Show it", USER)]);
    let asked = project.id("ship");

    let left_out: [&[&str]; 4] = [&["reject", "--id", &asked, "--note"], &["reject", "--note"], &["reject", "--id"], &["reject", "--id", &asked, "--id"]];
    let runs = left_out.map(|words| project.saga(words));

    assert_eq!(runs.each_ref().map(|run| run.code), [2; 4], "{}{}", runs[0].text, runs[1].text);
    assert_eq!((project.id("ship"), project.state("ship")), (asked, String::from("user")));
  }

  #[test]
  fn an_accept_lets_the_driver_go_on_to_the_next_stop() {
    let project = shipping(&[("Show it", USER), ("After", NEEDS_OK)]);
    let child = waiting(&project);

    project.saga(&["accept"]);
    let run = finished(child);

    assert_eq!(run.code, 2, "{}", run.text);
    has(&run.text, "Ship: stopped at step 2 of 2, for the agent\n");
  }
}

mod reading {
  use super::*;

  #[test]
  fn a_saga_s_own_words_for_how_often_it_runs_stand_under_its_name() {
    let project = Project::new();
    let steps = saga_of("Ship", &[("Collect it", NEEDS_OK)]);
    project.write("sagas/ship.toml", &steps.replacen("name = \"Ship\"", "name = \"Ship\"\nruns = \"every 6 hours\"", 1));
    project.write("sagas/odd.toml", &steps.replacen("name = \"Ship\"", "name = \"Ship\"\nruns = \" \"", 1));
    project.saga(&["start", "ship"]);

    let listed = project.saga(&["status", "--saga", "ship", "--steps"]);
    let odd = project.saga(&["start", "odd"]);

    assert!(listed.text.starts_with("Ship\n    runs every 6 hours\n"), "{}", listed.text);
    assert_eq!(odd.code, 2);
    has(&odd.text, "runs in sagas/odd.toml is empty: say how often the saga runs, such as \"every 6 hours\"");
  }

  #[test]
  fn the_list_names_each_saga_its_state_and_its_run() {
    let project = Project::new();
    project.start("ship", &saga_of("Ship", &[("First", NEEDS_OK)]));
    project.start("dock", &saga_of("Dock", &[("Show it", USER)]));
    project.start("anchor", &saga_of("Anchor", &[("First", PASS)]));
    project.saga(&["go"]);

    let list = project.saga(&["status", "--list"]);

    assert_eq!(list.code, 0, "{}", list.text);
    let lines: Vec<Vec<&str>> = list.text.lines().map(|line| line.split(' ').collect()).collect();
    let heads: Vec<&[&str]> = lines.iter().map(|line| &line[..3]).collect();
    assert_eq!(heads, [["anchor", "complete", "run"], ["dock", "user", "run"], ["ship", "agent", "run"]]);
    assert!(lines.iter().all(|line| line.len() == 4 && line[3].bytes().all(|byte| byte.is_ascii_digit())), "{}", list.text);
  }

  #[test]
  fn status_exits_by_whoever_the_work_waits_on() {
    let project = Project::new();
    let none = project.saga(&["status"]);
    project.start("ship", &saga_of("Ship", &[("Show it", USER), ("After", PASS)]));
    let user = project.saga(&["status"]);
    project.saga(&["accept"]);
    let running = project.saga(&["status"]);
    project.saga(&["go"]);
    let complete = project.saga(&["status"]);

    assert_eq!((none.code, user.code, running.code, complete.code), (2, 3, 1, 0));
    assert_eq!(complete.text, "Ship: complete\n");
  }

  #[test]
  fn the_step_list_shows_what_the_active_step_asks() {
    let project = shipping(&[("First", PASS), ("Show it", USER), ("After", PASS)]);
    project.saga(&["go"]);

    let steps = project.saga(&["status", "--steps", "--saga", "ship"]);

    assert_eq!(steps.code, 3, "{}", steps.text);
    let wanted = format!(
      "Ship\n  passed  1. First\n  active  2. Show it\n    stop     sign-off: Show it\n    asks     sign-off {}\n  locked  3. After\n",
      project.id("ship")
    );
    assert_eq!(steps.text, wanted);
  }

  #[test]
  fn the_replaced_commands_are_gone() {
    let project = shipping(&[("First", NEEDS_OK)]);
    project.saga(&["go"]);

    for args in [&["current"][..], &["list"], &["retry"], &["resolve", "1"], &["decline", "1", "why"], &["unlock", "x", "approve"], &["decide", "x", "accept"]] {
      let run = project.saga(args);
      assert_eq!(run.code, 2, "{:?}: {}", args, run.text);
      has(&run.text, "usage: saga ");
    }
    assert_eq!(project.state("ship"), "agent");
  }
}

mod order {
  use super::*;

  const PASS: &str = r#"{ gate = "command_succeed", run = "true" }"#;
  const REVIEW: &str = r#"{ gate = "agent_review" }"#;

  fn entry(id: &str, needs: &str, check: &str) -> String {
    format!("\n[[step]]\nid = \"{}\"\n{}prompt = \"Work {}\"\ncheck = {}\n", id, needs, id, check)
  }

  fn saga_with(entries: &[String]) -> String {
    format!("version = 1\nname = \"Order\"\n{}", entries.concat())
  }

  fn reviewing(needs: &str) -> Project {
    let project = Project::new();
    project.start("order", &saga_with(&[entry("a", "", PASS), entry("b", needs, REVIEW), entry("c", "", PASS)]));
    project.rejects(&["not yet"]);
    let run = project.saga(&["go", "--saga", "order"]);
    assert_eq!(run.code, 2, "{}", run.text);
    project
  }

  #[test]
  fn unfinished_work_never_goes_before_work_that_has_passed_whatever_it_needs() {
    for needs in ["", "needs = []\n"] {
      let project = reviewing("");
      let state = fs::read_to_string(project.root.join(".saga/state/order.toml")).unwrap();
      project.write("sagas/order.toml", &saga_with(&[entry("n", "", PASS), entry("a", needs, PASS), entry("b", "", REVIEW), entry("c", "", PASS)]));

      let gone = project.saga(&["go"]);
      let linted = project.saga(&["lint", "order"]);

      let refusal = "entry a has passed, so n cannot go before it: put n after it";
      assert_eq!(gone.code, 2, "{}", gone.text);
      has(&gone.text, refusal);
      assert_eq!(linted.code, 2, "{}", linted.text);
      has(&linted.text, &format!("error: {}", refusal));
      assert_eq!(fs::read_to_string(project.root.join(".saga/state/order.toml")).unwrap(), state);
    }
  }

  #[test]
  fn work_added_after_the_active_entry_waits_its_turn_and_keeps_the_round() {
    let project = reviewing("");
    project.write("sagas/order.toml", &saga_with(&[entry("a", "", PASS), entry("b", "", REVIEW), entry("n", "", PASS), entry("c", "", PASS)]));

    let run = project.saga(&["status"]);

    assert_eq!(run.code, 1, "{}", run.text);
    has(&project.status("order"), "Order: stopped at step 2 of 4, round 2, for the agent");
    has(&project.saga(&["status", "--steps"]).text, "  locked  3. Work n\n");
  }

  #[test]
  fn steps_added_to_the_last_passed_entry_of_a_complete_saga_reopen_it_at_the_first() {
    let project = Project::new();
    let chapter = |steps: &[(&str, &str)]| saga_of("Part", steps);
    project.write("chapters/part.toml", &chapter(&[("Work b", PASS)]));
    let included = "\n[[step]]\nid = \"b\"\nsaga = \"part\"\n";
    project.start("order", &saga_with(&[entry("a", "", PASS), String::from(included)]));
    assert_eq!(project.saga(&["go", "--saga", "order"]).code, 0);
    assert_eq!(project.state("order"), "complete");
    project.write("chapters/part.toml", &chapter(&[("Work b", PASS), ("More b", REVIEW)]));

    let run = project.saga(&["status"]);

    assert_eq!(run.code, 1, "{}", run.text);
    has(&project.status("order"), "Order: running step 3 of 3");
    has(&project.saga(&["status", "--steps"]).text, "  active  3. More b\n");
  }

  #[test]
  fn steps_added_to_two_passed_entries_put_in_another_order_are_refused() {
    let project = Project::new();
    let include = |id: &str| format!("\n[[step]]\nid = \"{}\"\nneeds = []\nsaga = \"{}\"\n", id, id);
    for id in ["a", "b"] {
      project.write(&format!("chapters/{}.toml", id), &saga_of("Part", &[("Work", PASS)]));
    }
    project.start("order", &saga_with(&[include("a"), include("b")]));
    assert_eq!(project.saga(&["go", "--saga", "order"]).code, 0);
    let state = fs::read_to_string(project.root.join(".saga/state/order.toml")).unwrap();
    for id in ["a", "b"] {
      project.write(&format!("chapters/{}.toml", id), &saga_of("Part", &[("Work", PASS), ("More", PASS)]));
    }
    project.write("sagas/order.toml", &saga_with(&[include("b"), include("a")]));

    let run = project.saga(&["go"]);

    assert_eq!(run.code, 2, "{}", run.text);
    has(&run.text, "entry b has passed: put the new steps in an entry of their own after the last one that passed");
    assert_eq!(fs::read_to_string(project.root.join(".saga/state/order.toml")).unwrap(), state);
  }
}

mod evidence {
  use super::*;

  const FOUND: &str = "a quoted line";
  const MISSING: &str = "a line that was never there";

  fn finding(problem: &str, lines: &str, level: &str) -> String {
    format!(r#"{{"rule": "it works", "at": "quoted.txt:1", "lines": "{}", "problem": "{}", "level": "{}", "harm": "high"}}"#, lines, problem, level)
  }

  fn rejection(findings: &[String]) -> String {
    format!("{{\"verdict\": \"reject\", \"id\": \"ID\", \"findings\": [{}]}}\n", findings.join(", "))
  }

  fn reviewed(findings: &[String]) -> Project {
    let project = shipping(&[("Review it", REVIEW), ("After", NEEDS_OK)]);
    project.write("answer", &rejection(findings));
    project
  }

  fn read(project: &Project, path: &str) -> String {
    fs::read_to_string(project.root.join(path)).unwrap_or_default()
  }

  fn go(project: &Project) -> String {
    project.saga(&["go", "--saga", "ship"]).text
  }

  fn steps(project: &Project) -> String {
    project.saga(&["status", "--saga", "ship", "--steps"]).text
  }

  fn log(project: &Project) -> String {
    project.saga(&["status", "--saga", "ship", "--agent-output", "--step", "1"]).text
  }

  #[test]
  fn the_worst_finding_is_listed_first_whatever_the_reviewer_s_order() {
    let harm = |harm: &str, problem: &str| finding(problem, FOUND, "certain").replace("high", harm);
    let project = reviewed(&[harm("low", "one"), harm("medium", "two"), harm("high", "three")]);

    let run = go(&project);

    has(
      &run,
      "finding: 1. high harm, certain: quoted.txt:1: three (rule: it works)\nfinding: 2. medium harm, certain: quoted.txt:1: two (rule: it works)\nfinding: 3. low harm, certain: quoted.txt:1: one (rule: it works)\n",
    );
  }

  #[test]
  fn a_quote_not_in_the_file_goes_back_and_the_second_answer_replaces_the_first() {
    let project = reviewed(&[finding("one", MISSING, "certain"), finding("two", FOUND, "certain")]);
    project.write("resent", &rejection(&[finding("three", FOUND, "certain")]));

    let run = go(&project);

    has(&run, "finding: 1. high harm, certain: quoted.txt:1: three (rule: it works)\n\nhint: ");
    let sent = read(&project, "sent-back.txt");
    has(&sent, "\n- high harm, certain: quoted.txt:1: one (rule: it works)\n\nThe brief again:\n\nReview step 1");
    assert!(!sent.contains("two"), "{}", sent);
    has(&log(&project), " sent back\n");
  }

  #[test]
  fn a_quote_still_not_in_the_file_is_skipped_and_the_step_passes_saying_so() {
    let project = reviewed(&[finding("one", MISSING, "certain")]);
    project.write("resent", &rejection(&[finding("one", MISSING, "certain")]));

    let run = go(&project);

    has(&run, "  reviewed 1. Review it (approved, 1 finding skipped)\n");
    has(
      &steps(&project),
      "    round 1\n      skipped  1. high harm, certain: quoted.txt:1: one (rule: it works): the quoted lines are not in quoted.txt\n",
    );
    has(&log(&project), "\nsaga: skipped: high harm, certain: quoted.txt:1: one (rule: it works): the quoted lines are not in quoted.txt\n");
  }

  #[test]
  fn a_reviewer_sent_back_that_gives_no_answer_leaves_its_first_one() {
    let project = reviewed(&[finding("one", MISSING, "certain"), finding("two", FOUND, "certain")]);
    project.write("resent", "thinking\n");
    project.write("reviewer.sh", &REVIEWER.replace("echo run >> reviews.txt", "echo run >> reviews.txt\nif [ -f sent-back.txt ]; then echo thinking; exit; fi"));

    let run = go(&project);

    has(&run, "finding: 1. high harm, certain: quoted.txt:1: two (rule: it works)\nskipped: 1 finding, kept in the agent log\n");
    assert_eq!(project.lines("reviews.txt"), 2);
  }

  #[test]
  fn lines_are_found_whatever_their_spacing_and_a_place_may_name_a_range_or_a_whole_path() {
    let project = shipping(&[("Review it", REVIEW), ("After", NEEDS_OK)]);
    project.write("quoted.txt", "fn a() {\n    let one = 1;\n\n    let two = 2;\n}\n");
    let at = |place: &str, lines: &str, problem: &str| finding(problem, lines, "certain").replace("quoted.txt:1", place);
    let whole = project.root.join("quoted.txt").display().to_string();
    let found = [at("quoted.txt:90", r"let one = 1;\nlet two = 2;", "one"), at("quoted.txt:2-4", r"\t let two = 2; \n}", "two"), at(&whole, "}", "three")];
    let missing = [
      at("quoted.txt:2", r"let two = 2;\nlet one = 1;", "four"),
      at("quoted.txt:2", r"fn a() {\nlet two = 2;", "five"),
      at("quoted.txt:2", "let one", "six"),
    ];
    let all = rejection(&[&found[..], &missing[..]].concat());
    project.write("answer", &all);
    project.write("resent", &all);

    let run = go(&project);

    has(
      &run,
      &format!(
        "finding: 1. high harm, certain: quoted.txt:90: one (rule: it works)\nfinding: 2. high harm, certain: quoted.txt:2-4: two (rule: it works)\nfinding: 3. high harm, certain: {}: three (rule: it works)\nskipped: 3 findings, ",
        whole
      ),
    );
    for problem in ["four", "five", "six"] {
      has(&steps(&project), &format!(": {} (rule: it works): the quoted lines are not in quoted.txt\n", problem));
    }
  }

  #[test]
  fn a_finding_that_is_not_six_filled_parts_is_no_answer() {
    let whole = finding("one", FOUND, "certain");
    let refused = [
      String::from(r#""quoted.txt:1: one""#),
      whole.replace(r#", "level": "certain""#, ""),
      whole.replace(r#", "harm": "high""#, ""),
      whole.replace(r#""level""#, r#""note": "x", "level""#),
      whole.replace("certain", "sure"),
      whole.replace("high", "huge"),
      whole.replace("it works", " "),
      whole.replace(FOUND, r"\n"),
    ];
    for finding in refused {
      let project = reviewed(std::slice::from_ref(&finding));

      let run = go(&project);

      assert!(run.contains("stop: stuck: the reviewer gave no answer\n"), "{} gave {}", finding, run);
      assert_eq!(project.lines("reviews.txt"), 2, "{}", finding);
    }
  }

  fn unwatched(findings: &[String]) -> Project {
    let project = reviewed(findings);
    project.write("slow", "");
    let mut running = project.spawn(&["go", "--saga", "ship"]);
    assert!(eventually(|| project.root.join("reviewing").exists()), "no reviewer started");
    running.child.kill().unwrap();
    running.child.wait().unwrap();
    let reviewer = read(&project, "reviewing").trim().parse().unwrap();
    project.remove("slow");
    assert!(eventually(|| lib::process::start_time(reviewer).is_none()), "the reviewer never ended");
    project
  }

  #[test]
  fn a_review_taken_over_skips_only_the_doubtful_and_asks_no_one_again() {
    let project = unwatched(&[finding("one", MISSING, "certain"), finding("two", FOUND, "likely"), finding("three", FOUND, "doubtful")]);

    let run = go(&project);

    has(
      &run,
      "finding: 1. high harm, certain: quoted.txt:1: one (rule: it works)\nfinding: 2. high harm, likely: quoted.txt:1: two (rule: it works)\nskipped: 1 finding, kept in the agent log\n",
    );
    assert_eq!(project.lines("sent-back.txt"), 0);
  }

  #[test]
  fn a_rejection_nobody_watched_is_shown_by_one_run_and_answered_by_the_next() {
    let project = unwatched(&[finding("one", FOUND, "certain")]);

    let shown = project.saga(&["go", "--saga", "ship"]);
    let shown_at = project.lines("reviews.txt");
    let answered = [(); 2].map(|()| {
      go(&project);
      project.lines("reviews.txt")
    });

    assert_eq!(shown.code, 2, "{}", shown.text);
    has(&shown.text, "finding: 1. high harm, certain: quoted.txt:1: one (rule: it works)\n");
    assert_eq!((shown_at, answered), (1, [2, 3]));
  }

  #[test]
  fn a_rejection_a_refused_start_records_is_still_shown_first() {
    let project = unwatched(&[finding("one", FOUND, "certain")]);
    project.write("sagas/other.toml", &saga_of("Other", &[("Wait", NEEDS_OK)]));
    assert_eq!(project.saga(&["start", "other"]).code, 2);
    has(&project.status("ship"), "finding: 1. high harm, certain: quoted.txt:1: one (rule: it works)\n");

    let shown = go(&project);

    has(&shown, "finding: 1. high harm, certain: quoted.txt:1: one (rule: it works)\n");
    assert_eq!(project.lines("reviews.txt"), 1);
  }

  #[test]
  fn a_rejection_a_session_driver_showed_is_answered_by_the_next_run() {
    let project = unwatched(&[finding("one", FOUND, "certain")]);

    let shown = finished(project.spawn(&["go", "--session", "s1"]));
    let shown_at = project.lines("reviews.txt");
    let answered = [(); 2].map(|()| {
      go(&project);
      project.lines("reviews.txt")
    });

    has(&shown.text, "finding: 1. high harm, certain: quoted.txt:1: one (rule: it works)\n");
    assert_eq!((shown_at, answered), (1, [2, 3]));
  }

  #[test]
  fn a_doubtful_finding_is_skipped_without_another_run() {
    let project = reviewed(&[finding("one", MISSING, "doubtful"), finding("two", MISSING, "doubtful")]);

    let run = go(&project);

    has(&run, "  reviewed 1. Review it (approved, 2 findings skipped)\n");
    has(&steps(&project), "      skipped  2. high harm, doubtful: quoted.txt:1: two (rule: it works): doubtful\n");
    assert_eq!(project.lines("reviews.txt"), 1);
  }

  #[test]
  fn a_likely_finding_stands_as_the_reviewer_gave_it_with_no_other_run() {
    let project = reviewed(&[finding("one", FOUND, "likely"), finding("two", FOUND, "certain"), finding("three", FOUND, "doubtful")]);

    let run = go(&project);

    let open = "finding: 1. high harm, likely: quoted.txt:1: one (rule: it works)\nfinding: 2. high harm, certain: quoted.txt:1: two (rule: it works)\nskipped: 1 finding, kept in the agent log\n\nhint: ";
    has(&run, open);
    has(&project.status("ship"), open);
    has(&log(&project), " rejected\n");
    assert_eq!(log(&project).matches("run: started ").count(), 1);
    assert_eq!(project.lines("reviews.txt"), 1);
    assert_eq!(project.saga(&["status", "--saga", "ship", "--tokens"]).text, "1 1 reviewer 0 0 unknown\n");
  }

  #[test]
  fn a_passed_step_keeps_what_each_round_skipped() {
    let project = reviewed(&[finding("one", FOUND, "certain"), finding("two", FOUND, "doubtful")]);
    go(&project);
    project.write("answer", &rejection(&[finding("three", FOUND, "doubtful")]));

    let run = go(&project);

    has(&run, "  reviewed 1. Review it (approved, 1 finding skipped, 2 rounds)\n");
    let kept = "    round 1\n      answered 1. high harm, certain: quoted.txt:1: one (rule: it works)\n      skipped  1. high harm, doubtful: quoted.txt:1: two (rule: it works): doubtful\n    round 2\n      skipped  1. high harm, doubtful: quoted.txt:1: three (rule: it works): doubtful\n";
    has(&steps(&project), kept);
  }
}

#[test]
fn a_program_s_warning_is_marked_in_the_log_and_the_agent_s_own_lines_are_not() {
  let warned = "echo 'unknown model' >&2; echo '{\"tokens\": {\"new\": 3, \"cached\": 4}}' >&2\n";
  let project = Project::new();
  project.write("reviewer.sh", &format!("{}echo 'I read it.'\n{}", warned, REVIEWER));
  project.write("builder.sh", &format!("cat > brief.txt\n{}echo 'I built it.'\n", warned));
  project.start("ship", &saga_of("Ship", &[("Build it", "{ gate = \"agent_build\", run = \"exit 0\" }"), ("Judge it", REVIEW)]));

  let ran = project.saga(&["go"]);

  has(&ran.text, "Ship: complete\n");
  for (step, said) in [("1", "I built it."), ("2", "I read it.")] {
    let log = project.saga(&["status", "--saga", "ship", "--agent-output", "--step", step]).text;
    has(&log, "\nstderr+ unknown model\n");
    has(&log, &format!("\n{}\n", said));
    has(&log, "\n{\"tokens\": {\"new\": 3, \"cached\": 4}}\n");
  }
}

#[test]
fn a_reviewer_who_quotes_a_marked_warning_is_not_logged_as_warning() {
  let project = Project::new();
  project.write("reviewer.sh", &format!("echo 'unknown model' >&2\necho 'stderr+ unknown model'\n{}", REVIEWER));
  project.start("ship", &saga_of("Ship", &[("Judge it", REVIEW)]));

  project.saga(&["go"]);

  let log = project.saga(&["status", "--saga", "ship", "--agent-output", "--step", "1"]).text;
  let warned = log.lines().filter(|line| *line == "stderr+ unknown model").count();
  let quoted = log.lines().filter(|line| *line == " stderr+ unknown model").count();
  assert_eq!((warned, quoted), (1, 1), "{}", log);
}

mod a_when {
  use super::*;

  const FAILS: &str = r#"{ gate = "command_succeed", run = "exit 1" }"#;

  fn step(prompt: &str, more: &str, check: &str) -> String {
    format!("\n[[step]]\nprompt = \"{}\"\n{}\ncheck = {}\n", prompt, more, check)
  }

  fn chapter(id: &str, saga: &str, more: &str) -> String {
    format!("\n[[step]]\nid = \"{}\"\nlabel = \"{}\"\nsaga = \"{}\"\n{}\n", id, id.to_uppercase(), saga, more)
  }

  fn saga(steps: &[String]) -> String {
    format!("version = 1\nname = \"Ship\"\n{}", steps.concat())
  }

  fn started(chapters: &[(&str, &[String])], steps: &[String]) -> Project {
    let project = Project::new();
    for (name, steps) in chapters {
      project.write(&format!("chapters/{}.toml", name), &saga(steps));
    }
    project.start("ship", &saga(steps));
    project
  }

  fn begun(text: &str) -> Project {
    let project = Project::new();
    project.start("ship", text);
    project
  }

  fn go(project: &Project) -> Run {
    project.saga(&["go", "--saga", "ship"])
  }

  fn steps(project: &Project) -> String {
    project.saga(&["status", "--steps", "--saga", "ship"]).text
  }

  fn events(project: &Project) -> Vec<String> {
    let log = fs::read_to_string(project.root.join(".saga/history/ship.log")).unwrap();
    log.lines().map(|line| String::from(line.splitn(4, ' ').nth(3).unwrap())).collect()
  }

  fn refusal(text: &str) -> Run {
    let project = Project::new();
    project.write("chapters/fix.toml", &saga(&[step("Fix it", "when = \"echo yes\"", PASS)]));
    project.write("sagas/ship.toml", text);
    project.saga(&["start", "ship"])
  }

  #[test]
  fn a_when_whose_run_was_killed_is_asked_again_by_its_session_and_wakes_nobody() {
    let project = Project::new();
    project.start(
      "ship",
      &saga(&[step("Do it", &format!("when = \"echo asked >> asked.txt; {}; echo work\"", WAITS), r#"{ gate = "command_succeed", run = "touch did" }"#)]),
    );
    let mut running = project.spawn(&["go", "--saga", "ship", "--session", "s1"]);
    assert!(eventually(|| project.root.join("asking").exists()), "the when never began");
    running.child.kill().unwrap();
    running.child.wait().unwrap();
    project.write("ok", "");

    let again = finished(project.spawn(&["go", "--session", "s1"]));

    lacks(&again.text, "interrupted");
    has(&again.text, "Ship: complete\n");
    let told = events(&project).join("\n");
    lacks(&told, "interrupted");
    lacks(&told, "failed");
    assert_eq!(fs::read_to_string(project.root.join("asked.txt")).unwrap(), "asked\nasked\n");
    assert!(project.root.join("did").exists(), "the step was skipped");
  }

  #[test]
  fn a_step_with_nothing_to_do_is_skipped_and_one_with_something_runs() {
    let project = started(&[], &[step("One", "when = \"echo; true\"", FAILS), step("Two", "when = \"echo a.rs\"", FAILS)]);

    let run = go(&project);

    assert_eq!(run.code, 2, "{}", run.text);
    has(&run.text, "skipped step 1: nothing from: echo; true\n");
    has(&run.text, "since your last answer:\n  skipped step 1: nothing from: echo; true\n");
    has(&run.text, "Ship: stopped at step 2 of 2, for the agent\n");
    has(&steps(&project), "  skipped 1. One\n    reason   nothing from: echo; true\n  active  2. Two\n");
    assert_eq!(events(&project)[0], "Step 1 skipped: One: nothing from: echo; true");
    lacks(&events(&project).join("\n"), "passed");
  }

  #[test]
  fn a_chapter_ends_with_its_last_step_and_not_with_its_labeled_one() {
    let labeled = |label: &str, prompt: &str, when: &str| step(prompt, when, PASS).replacen("[[step]]\n", &format!("[[step]]\nlabel = \"{label}\"\n"), 1);
    let nothing = "when = \"true\"";
    for (first, second, word) in [("", "", "passed"), ("", nothing, "passed"), (nothing, "", "passed"), (nothing, nothing, "skipped")] {
      let project = started(
        &[],
        &[step("Before", "", PASS), labeled("Build", "One", first), step("Two", second, PASS), step("Three", second, PASS), labeled("Dock", "Four", "")],
      );

      let run = go(&project);

      assert_eq!(run.code, 0, "{}", run.text);
      let ends: Vec<String> = events(&project)
        .into_iter()
        .filter(|event| !event.starts_with("Run ended"))
        .map(|event| event.split(": ").take(2).collect::<Vec<&str>>().join(": "))
        .collect();
      let said = |skipped: &str| if skipped.is_empty() { "passed" } else { "skipped" };
      let wanted = [
        String::from("Step 1 passed: Before"),
        format!("Step 2 {}: One", said(first)),
        format!("Step 3 {}: Two", said(second)),
        format!("Step 4 {}: Three", said(second)),
        format!("Chapter 1 {word}: Build"),
        String::from("Step 5 passed: Four"),
        String::from("Chapter 2 passed: Dock"),
        String::from("Saga complete"),
      ];
      assert_eq!(ends, wanted);
    }
  }

  #[test]
  fn what_a_when_writes_to_standard_error_is_not_something_to_do() {
    let project = started(&[], &[step("One", "when = \"echo looked >&2\"", FAILS), step("Two", "", PASS)]);

    let run = go(&project);

    assert_eq!(run.code, 0, "{}", run.text);
    has(&run.text, "skipped step 1: nothing from: echo looked >&2\n");
  }

  #[test]
  fn a_when_runs_as_a_check_does_and_reads_no_input() {
    let project = started(&[], &[step("One", "when = \"printenv SAGA_CHECK > marked; cat\"", FAILS), step("Two", "", PASS)]);
    project.write("typed", "read me\n");

    let typed = fs::File::open(project.root.join("typed")).unwrap();
    let run = Run::from(project.command(&["go", "--saga", "ship"]).stdin(typed).output().unwrap());

    assert_eq!(run.code, 0, "{}", run.text);
    has(&run.text, "skipped step 1: ");
    assert_eq!(project.lines("marked"), 1);
  }

  #[test]
  fn an_empty_answer_skips_a_whole_chapter_and_meets_the_needs_on_it() {
    let bench = [step("Run it", "", FAILS), step("Read it", "", REVIEW)];
    let more = "when = \"\"\"\ntrue\n  true\"\"\"";
    let after = "\n[[step]]\nid = \"b\"\nlabel = \"B\"\nneeds = [\"a\"]\nprompt = \"After\"\ncheck = { gate = \"command_succeed\", run = \"exit 0\" }\n";
    let project = started(&[("bench", &bench)], &[chapter("a", "bench", more), String::from(after)]);

    let run = go(&project);

    assert_eq!(run.code, 0, "{}", run.text);
    has(&run.text, "skipped steps 1 to 2: nothing from: true true\npassed step 3\n");
    let told = [
      "Step 1 skipped: Run it: nothing from: true true",
      "Step 2 skipped: Read it: nothing from: true true",
      "Chapter 1 skipped: A",
      "Step 3 passed: After",
      "Chapter 2 passed: B",
      "Saga complete",
    ];
    let kept: Vec<String> = events(&project).into_iter().filter(|event| !event.starts_with("Run ended")).collect();
    assert_eq!(kept, told);
    assert_eq!(project.lines("reviews.txt"), 0);
  }

  #[test]
  fn a_milestone_passes_unless_all_its_steps_were_skipped() {
    let milestone = |label: &str| format!("\n[[step]]\nmilestone = \"{}\"\n", label);
    let skipped = || step("Skip", "when = \"true\"", PASS);
    let project = started(&[], &[milestone("None"), skipped(), milestone("Some"), step("Do", "", PASS), skipped()]);

    go(&project);

    let events = events(&project).join("\n");
    lacks(&events, "Milestone 1 passed");
    has(&events, "Milestone 2 passed: Some\nSaga complete");
  }

  #[test]
  fn a_chapter_with_one_passed_step_passes_when_its_last_is_skipped() {
    let work = [step("Do", "", PASS), step("Extra", "when = \"true\"", PASS)];
    let project = started(&[("work", &work)], &[chapter("a", "work", "")]);

    go(&project);

    let events = events(&project).join("\n");
    has(&events, "Step 2 skipped: Extra: nothing from: true\nChapter 1 passed: A\nSaga complete");
  }

  #[test]
  fn a_when_that_fails_stops_for_the_agent_and_is_asked_again() {
    let project = started(&[], &[step("Build", "next = \"mend the build\"\nwhen = \"echo listed; echo broken >&2; test -f ok\"", PASS)]);

    let run = go(&project);

    assert_eq!(run.code, 2, "{}", run.text);
    has(
      &run.text,
      "stop: when failed: `echo listed; echo broken >&2; test -f ok` exited with exit status: 1, expected 0\n  listed\n  broken\nprompt: Build\n",
    );
    has(&run.text, "hint: the step has not begun: saga asks its when again when you go\n");
    has(&run.text, "next: fix what failed, then run saga go\n");
    has(&events(&project)[0], "Check failed on step 1: `echo listed;");
    assert_eq!(project.lines(".saga/logs/ship.log"), 0);
    project.write("ok", "");
    let again = go(&project);
    assert_eq!(again.code, 0, "{}", again.text);
    has(&again.text, "passed step 1\n");
  }

  #[test]
  fn a_when_that_keeps_failing_counts_toward_the_round_cap() {
    let project = started(&[], &[step("Build", "when = \"exit 3\"", PASS)]);
    project.cap(2);

    go(&project);
    go(&project);
    let capped = go(&project);

    has(&capped.text, "stop: stuck: failed 2 times, the last: `exit 3` exited with exit status: 3, expected 0\n");
  }

  #[test]
  fn when_is_asked_once_for_a_step_that_runs() {
    let project = started(&[], &[step("Build", "when = \"echo asked >> asked; cat asked\"", NEEDS_OK)]);

    go(&project);
    project.write("ok", "");
    go(&project);

    assert_eq!(project.lines("asked"), 1);
  }

  #[test]
  fn the_outermost_when_is_asked_first_and_a_skip_asks_no_other() {
    let inner = [step("First", "when = \"echo inner >> asked; test ! -f all\"", FAILS), step("Second", "", PASS)];
    let outer = |last: &str| format!("when = \"echo outer >> asked; {}\"", last);
    let runs = started(&[("inner", &inner)], &[chapter("a", "inner", &outer("echo yes"))]);
    let skips = started(&[("inner", &inner)], &[chapter("a", "inner", &outer("true"))]);

    has(&go(&runs).text, "skipped step 1: nothing from: echo inner >> asked; test ! -f all\npassed step 2\n");
    has(&go(&skips).text, "skipped steps 1 to 2: nothing from: echo outer >> asked; true\n");

    assert_eq!(fs::read_to_string(runs.root.join("asked")).unwrap(), "outer\ninner\n");
    assert_eq!(fs::read_to_string(skips.root.join("asked")).unwrap(), "outer\n");
  }

  #[test]
  fn a_chapter_that_opens_with_a_sign_off_asks_its_when_before_the_user() {
    let sign_off = [step("Look at it", "", USER)];
    let when = "when = \"cat found\"";
    let empty = started(&[("look", &sign_off)], &[step("Write", "", PASS), chapter("a", "look", when)]);
    let found = started(&[("look", &sign_off)], &[step("Write", "", PASS), chapter("a", "look", when)]);
    empty.write("found", "");
    found.write("found", "a.rs\n");

    let skipped = go(&empty);
    let asked = go(&found);

    has(&skipped.text, "skipped step 2: nothing from: cat found\n");
    lacks(&events(&empty).join("\n"), "waits for the user");
    has(&asked.text, "Ship: stopped at step 2 of 2, for the user\n");
    assert_eq!((empty.requests(), found.requests()), (0, 1));
  }

  // Each `when` lists the files written since the date it is given, so a skip or a run tells the date.
  #[test]
  fn saga_state_is_dated_when_the_work_before_the_step_began() {
    let writes = |path: &str| format!(r#"{{ gate = "command_succeed", run = "sleep 0.05; touch {}" }}"#, path);
    let since = |path: &str| format!("when = \"find {} -newer \\\"$SAGA_STATE\\\"\"", path);
    let work = [step("Write", "", &writes("first")), step("Same chapter", &since("first"), PASS)];
    let steps = [
      chapter("a", "work", ""),
      step("Not since a began", &format!("id = \"b\"\n{}", since("old")), PASS),
      step("Since a began", &format!("id = \"c\"\n{}", since("first")), PASS),
      step("Not since c began", &format!("id = \"d\"\n{}", since("first")), PASS),
      step("Since the earliest need", &format!("id = \"e\"\nneeds = [\"a\", \"c\"]\n{}", since("first")), PASS),
    ];
    let project = Project::new();
    project.write("old", "");
    std::thread::sleep(Duration::from_millis(50));
    project.write("chapters/work.toml", &saga(&work));
    project.start("ship", &saga(&steps));

    let run = go(&project);

    assert_eq!(run.code, 0, "{}", run.text);
    let told: Vec<&str> = run.text.lines().take_while(|line| !line.starts_with("Ship: ")).map(|line| line.split(':').next().unwrap()).collect();
    assert_eq!(told, ["passed step 1", "passed step 2", "skipped step 3", "passed step 4", "skipped step 5", "passed step 6"]);
  }

  #[test]
  fn a_when_on_the_first_entry_is_dated_when_the_saga_began() {
    let text = saga(&[step("First", "when = \"find a.rs -newer \\\"$SAGA_STATE\\\"\"", PASS)]);
    let before = Project::new();
    before.write("a.rs", "");
    std::thread::sleep(Duration::from_millis(50));
    before.start("ship", &text);
    let after = begun(&text);
    std::thread::sleep(Duration::from_millis(50));
    after.write("a.rs", "");

    has(&go(&before).text, "skipped step 1: ");
    has(&go(&after).text, "passed step 1\n");
  }

  #[test]
  fn a_skip_is_kept_through_an_edit_and_forgotten_by_a_new_start() {
    let text = |when: &str| saga(&[step("One", &format!("id = \"a\"\nwhen = \"{}\"", when), PASS), step("Two", "id = \"b\"", NEEDS_OK)]);
    let project = begun(&text("true"));
    go(&project);

    project.write("sagas/ship.toml", &text("echo yes"));
    has(&go(&project).text, "took the edited saga\n");
    has(&steps(&project), "  skipped 1. One\n    reason   nothing from: true\n");

    project.saga(&["start", "--force", "ship"]);
    lacks(&steps(&project), "skipped");
    has(&go(&project).text, "passed step 1\n");
  }

  #[test]
  fn a_step_may_be_added_at_the_end_of_a_chapter_that_runs_after_its_when_was_asked() {
    let work = [step("First", "", PASS), step("Second", "", NEEDS_OK)];
    let project = started(&[("work", &work)], &[chapter("work", "work", "when = \"echo a.rs\"")]);
    assert_eq!(go(&project).code, 2);

    project.write("chapters/work.toml", &saga(&[work.concat(), step("Third", "", PASS)]));
    let run = go(&project);

    has(&run.text, "Ship: stopped at step 2 of 3, for the agent\n");
  }

  #[test]
  fn removing_a_skipped_step_says_so_and_adding_it_again_below_runs_it() {
    let text = |steps: &str| format!("version = 1\nname = \"Ship\"\n{}", steps);
    let one = |id: &str, when: &str| step("One", &format!("id = \"{}\"\n{}", id, when), PASS);
    let two = step("Two", "id = \"b\"", NEEDS_OK);
    let project = begun(&text(&[one("a", "when = \"true\""), two.clone()].concat()));
    go(&project);

    project.write("sagas/ship.toml", &text(&[two, one("c", "")].concat()));
    project.write("ok", "");
    let run = go(&project);

    has(&run.text, "took the edited saga\n  removes One: skipped\n");
    has(&run.text, "passed step 2\n");
  }

  #[test]
  fn taking_a_failing_when_out_begins_the_step() {
    let text = |when: &str| saga(&[step("One", &format!("id = \"a\"\n{}", when), PASS)]);
    let project = begun(&text("when = \"exit 1\""));
    go(&project);

    project.write("sagas/ship.toml", &text(""));

    let status = project.status("ship");
    lacks(&status, "failed");
    has(&go(&project).text, "passed step 1\n");
  }

  #[test]
  fn a_when_is_refused_where_it_could_drop_a_review_or_ask_nothing() {
    let on = |check: &str| refusal(&saga(&[step("Look", "when = \"true\"", check)]));
    let blank = refusal(&saga(&[step("Do", "when = \" \"", PASS)]));
    let fix = refusal(&saga(&[step("Look", "on_dirty = \"fix\"", REVIEW)]));
    let milestone = refusal(&saga(&[String::from("\n[[step]]\nmilestone = \"M\"\nwhen = \"true\"\n"), step("Do", "", PASS)]));

    let said = |gate: &str| format!("step 1 of sagas/ship.toml: when is not allowed on {} step: put it on the chapter\n", gate);
    for (run, wanted) in [
      (on(REVIEW), said("an agent_review")),
      (on(USER), said("a user_review")),
      (blank, String::from("step 1 of sagas/ship.toml: when must name a command\n")),
      (fix, String::from("the fix `Fix it` in chapters/fix.toml holds when or not_before, which a fix does not take\n")),
      (milestone, String::from("step 1 of sagas/ship.toml: a milestone entry holds only its label\n")),
    ] {
      assert_eq!(run.code, 2, "{}", run.text);
      has(&run.text, &wanted);
    }
  }

  #[test]
  fn a_running_when_is_named_and_an_interrupted_one_counts_as_nothing() {
    let project = started(&[], &[step("One", &format!("when = \"{}\"", WAITS), PASS)]);
    let mut running = project.spawn(&["go", "--saga", "ship"]);
    assert!(eventually(|| project.root.join("asking").exists()));

    let status = project.status("ship");
    has(&status, "running: when\n");
    running.child.kill().unwrap();
    running.child.wait().unwrap();

    has(&project.saga(&["stop", "--saga", "ship"]).text, "Ship: ");
    let told = events(&project).join("\n");
    lacks(&told, "interrupted");
    lacks(&told, "failed");
  }
}

mod a_time_to_wait_for {
  use super::*;

  const FAR: &str = "2999-12-28 09:00";
  const PAST: &str = "2020-12-28 09:00";

  fn step(prompt: &str, more: &str, check: &str) -> String {
    format!("\n[[step]]\nprompt = \"{}\"\n{}\ncheck = {}\n", prompt, more, check)
  }

  fn entry(id: &str, saga: &str, more: &str) -> String {
    format!("\n[[step]]\nid = \"{}\"\nlabel = \"{}\"\nsaga = \"{}\"\n{}\n", id, id.to_uppercase(), saga, more)
  }

  fn until(time: &str) -> String {
    format!("not_before = \"{}\"", time)
  }

  fn saga(steps: &[String]) -> String {
    format!("version = 1\nname = \"Ship\"\n{}", steps.concat())
  }

  fn started(steps: &[String]) -> Project {
    let project = Project::new();
    project.start("ship", &saga(steps));
    project
  }

  fn go(project: &Project) -> Run {
    project.saga(&["go", "--saga", "ship"])
  }

  fn edited(project: &Project, from: &str, to: &str) {
    let text = fs::read_to_string(project.root.join("sagas/ship.toml")).unwrap();
    assert!(text.contains(from), "no {:?} in:\n{}", from, text);
    project.write("sagas/ship.toml", &text.replace(from, to));
  }

  fn leaves(file: &str) -> String {
    format!(r#"{{ gate = "command_succeed", run = "touch {}" }}"#, file)
  }

  fn ran(project: &Project, file: &str) -> bool {
    project.root.join(file).exists()
  }

  #[test]
  fn a_step_whose_time_is_ahead_stops_the_run_and_nobody_answers_it() {
    let project = started(&[step("First", "", PASS), step("Second", &until(FAR), &leaves("second"))]);

    let run = go(&project);
    let again = project.saga(&["go"]);
    let status = project.saga(&["status"]);

    let block = [
      "Ship: waiting at step 2 of 2",
      "stop: waits until 2999-12-28 09:00",
      "prompt: Second",
      "check: command `touch second` must pass",
      "",
      "hint: saga goes on by itself then; to move it, edit not_before in the saga file",
      "rule: never loosen a check, and leave saga accept and saga reject to the user",
      "next: stop",
      "",
    ]
    .join("\n");
    assert_eq!(run.code, 0, "{}", run.text);
    has(&run.text, "since your last answer:\n  passed 1. First\nstop: waits until 2999-12-28 09:00\n");
    assert_eq!((again.code, again.text.as_str()), (0, block.as_str()));
    assert_eq!((status.code, status.text), (1, block));
    assert_eq!(project.state("ship"), "running");
    assert!(!ran(&project, "second"));
  }

  #[test]
  fn a_time_that_has_passed_holds_nothing_back() {
    let project = started(&[step("First", &until(PAST), &leaves("first"))]);

    let run = go(&project);

    assert_eq!(run.code, 0, "{}", run.text);
    has(&run.text, "passed step 1\n");
    assert!(ran(&project, "first") && project.state("ship") == "complete");
  }

  // The zone puts the next minute of the local time five seconds from now, so the test needn't wait for one.
  fn soon() -> (String, String, u64) {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let at = now + 5;
    let zone = format!("TST+0:00:{:02}", at % 60);
    let either = format!("date -d @{at} '+%F %H:%M' 2>/dev/null || date -r {at} '+%F %H:%M'");
    let date = Command::new("sh").env("TZ", &zone).args(["-c", &either]).output().unwrap();
    (zone, String::from(String::from_utf8(date.stdout).unwrap().trim()), at)
  }

  #[test]
  fn a_driver_waits_and_goes_on_by_itself_once_the_time_has_come() {
    let project = started(&[step("First", &until(FAR), r#"{ gate = "command_succeed", run = "date +%s > first" }"#), step("Second", "", NEEDS_OK)]);
    let (zone, time, at) = soon();
    edited(&project, FAR, &time);

    let driver = running(project.command(&["go", "--session", "s1"]).env("TZ", &zone));
    let said = format!("waiting until {}\n", time);
    assert!(eventually(|| driver.stdout.text().contains(&said)), "{}", driver.stdout.text());
    let woken = finished(driver);

    let ran = fs::read_to_string(project.root.join("first")).unwrap().trim().parse::<u64>().unwrap();
    assert!(ran >= at, "ran at {} rather than {}", ran, at);
    assert_eq!(woken.code, 2, "{}", woken.text);
    has(&woken.text, "Ship: stopped at step 2 of 2, for the agent\n");
    assert_eq!(woken.text.matches(&said).count(), 1, "{}", woken.text);
    lacks(&woken.text, "waiting for the user");
  }

  #[test]
  fn a_driver_that_waits_for_the_user_too_says_so() {
    let project = started(&[step("First", &until(FAR), PASS)]);
    project.start("other", &saga_of("Other", &[("Show it", USER)]));

    let driver = project.spawn(&["go", "--session", "s1"]);

    assert!(eventually(|| driver.stdout.text().contains("waiting for the user\n")), "{}", driver.stdout.text());
    lacks(&driver.stdout.text(), "waiting until");
  }

  #[test]
  fn a_pause_over_the_wait_is_lifted_and_the_wait_still_holds() {
    let project = started(&[step("First", &until(FAR), &leaves("first"))]);
    go(&project);

    let paused = project.saga(&["stop", "--saga", "ship"]);
    let (state, lifted) = (project.state("ship"), go(&project));

    has(&paused.text, "Ship: paused at step 1 of 1\n");
    assert_eq!((state.as_str(), lifted.code), ("paused", 0));
    has(&lifted.text, "Ship: waiting at step 1 of 1\n");
    assert!(!ran(&project, "first"));
  }

  #[test]
  fn an_edit_moves_the_time_or_takes_it_away() {
    for to in [until(PAST), String::new()] {
      let project = started(&[step("First", &until(FAR), &leaves("first"))]);
      go(&project);

      edited(&project, &until(FAR), &until("2999-12-29 10:30"));
      let later = go(&project);
      edited(&project, &until("2999-12-29 10:30"), &to);
      let now = go(&project);

      has(&later.text, "stop: waits until 2999-12-29 10:30\n");
      assert_eq!(now.code, 0, "{}", now.text);
      assert!(ran(&project, "first"), "{}", now.text);
    }
  }

  #[test]
  fn a_step_that_has_begun_never_waits_again() {
    let project = started(&[step("First", "label = \"One\"", NEEDS_OK)]);
    assert_eq!(go(&project).code, 2);

    edited(&project, "label = \"One\"", &format!("label = \"One\"\n{}", until(FAR)));
    project.write("ok", "");
    let run = go(&project);

    assert_eq!(run.code, 0, "{}", run.text);
    has(&run.text, "passed step 1\n");
  }

  #[test]
  fn the_time_comes_first_and_the_when_beside_it_after() {
    let when = "when = \"touch asked\"";
    let project = started(&[step("First", &format!("{}\n{}", when, until(FAR)), PASS), step("Second", "", PASS)]);

    let held = go(&project);
    let asked = ran(&project, "asked");
    edited(&project, &until(FAR), &until(PAST));
    let run = go(&project);

    has(&held.text, "stop: waits until 2999-12-28 09:00\n");
    assert!(!asked && ran(&project, "asked"));
    has(&run.text, "skipped step 1: nothing from: touch asked\n");
  }

  #[test]
  fn a_when_that_failed_waits_for_a_time_added_to_it() {
    let project = started(&[step("First", "when = \"touch asked; exit 1\"", PASS)]);
    assert_eq!(go(&project).code, 2);
    project.remove("asked");

    edited(&project, "when = ", &format!("{}\nwhen = ", until(FAR)));
    let held = go(&project);

    assert_eq!(held.code, 0, "{}", held.text);
    has(&held.text, "Ship: waiting at step 1 of 1\nstop: waits until 2999-12-28 09:00\n");
    assert!(!ran(&project, "asked"));
  }

  #[test]
  fn an_entry_holds_back_every_step_it_includes_until_the_later_time() {
    let project = Project::new();
    project.write("chapters/round.toml", &saga(&[step("Collect", &until("2998-01-01 08:00"), &leaves("one")), step("Write", "", &leaves("two"))]));
    project.start("ship", &saga(&[entry("a", "round", &until(FAR))]));

    let outer = go(&project);
    edited(&project, &until(FAR), &until(PAST));
    let inner = go(&project);

    has(&outer.text, "Ship: waiting at step 1 of 2\nstop: waits until 2999-12-28 09:00\n");
    has(&inner.text, "stop: waits until 2998-01-01 08:00\n");
    assert!(!ran(&project, "one") && !ran(&project, "two"));
  }

  #[test]
  fn an_entry_s_time_taken_away_once_it_has_passed_leaves_what_its_steps_ask_in_place() {
    for (more, held) in [(until(FAR), "Ship: waiting at step 1 of 1\n"), (String::from("when = \"echo >> asked; test -f listed && cat listed\""), "stop: when failed: ")] {
      for outer in [until(PAST), format!("{}\nwhen = \"echo yes\"", until(PAST))] {
        let project = Project::new();
        project.write("chapters/round.toml", &saga(&[step("Collect", &more, &leaves("one"))]));
        project.start("ship", &saga(&[entry("a", "round", &outer)]));

        let before = go(&project);
        edited(&project, &outer, "");
        let after = go(&project);

        has(&before.text, held);
        has(&after.text, held);
        assert!(!ran(&project, "one"), "{}", after.text);
      }
    }
  }

  #[test]
  fn a_time_taken_away_inside_an_entry_asks_nothing_of_it_again() {
    let project = Project::new();
    project.write("chapters/round.toml", &saga(&[step("Collect", &until(FAR), &leaves("one"))]));
    project.start("ship", &saga(&[entry("a", "round", "when = \"echo yes | tee -a outer\"")]));

    let held = go(&project);
    project.write("chapters/round.toml", &saga(&[step("Collect", "", &leaves("one"))]));
    let run = go(&project);

    has(&held.text, "Ship: waiting at step 1 of 1\n");
    assert_eq!((run.code, project.lines("outer")), (0, 1), "{}", run.text);
    assert!(ran(&project, "one"));
  }

  #[test]
  fn an_answered_when_taken_away_leaves_the_time_and_the_when_inside_it_to_come() {
    let project = Project::new();
    project.write("chapters/collect.toml", &saga(&[step("Collect", "when = \"touch inner\"", &leaves("one"))]));
    project.write("chapters/round.toml", &saga(&[entry("b", "collect", &format!("{}\nwhen = \"echo yes | tee middle\"", until(FAR)))]));
    project.start("ship", &saga(&[entry("a", "round", "when = \"echo yes\"")]));

    let held = go(&project);
    edited(&project, "when = \"echo yes\"", "");
    let still = go(&project);
    project.write("chapters/round.toml", &saga(&[entry("b", "collect", "when = \"echo yes | tee middle\"")]));
    let asked = ran(&project, "inner");
    let run = go(&project);

    has(&held.text, "Ship: waiting at step 1 of 1\n");
    has(&still.text, "Ship: waiting at step 1 of 1\n");
    assert!(!asked && ran(&project, "middle") && ran(&project, "inner") && !ran(&project, "one"));
    has(&run.text, "skipped step 1: nothing from: touch inner\n");
  }

  #[test]
  fn an_outer_time_moved_one_file_inwards_leaves_the_innermost_one_to_wait_for() {
    let project = Project::new();
    project.write("chapters/collect.toml", &saga(&[step("Collect", &until(FAR), &leaves("one"))]));
    project.write("chapters/round.toml", &saga(&[entry("b", "collect", "when = \"echo yes\"")]));
    project.start("ship", &saga(&[entry("a", "round", &until(PAST))]));

    let held = go(&project);
    project.write("chapters/round.toml", &saga(&[entry("b", "collect", &format!("{}\nwhen = \"echo yes\"", until(PAST)))]));
    edited(&project, &until(PAST), "");
    let still = go(&project);

    has(&held.text, "Ship: waiting at step 1 of 1\n");
    has(&still.text, "Ship: waiting at step 1 of 1\n");
    assert!(!ran(&project, "one"));
  }

  #[test]
  fn a_time_and_a_when_still_count_wherever_an_edit_puts_them() {
    for (more, held) in [(until(FAR), "Ship: waiting at step 1 of 1\n"), (String::from("when = \"test -f listed && cat listed\""), "stop: when failed: ")] {
      let project = Project::new();
      project.write("chapters/collect.toml", &saga(&[step("Collect", &more, &leaves("one"))]));
      project.write("chapters/round.toml", &saga(&[entry("b", "collect", "")]));
      project.start("ship", &saga(&[entry("a", "round", "when = \"echo yes | tee -a outer\"")]));

      let first = go(&project);
      edited(&project, "saga = \"round\"", "saga = \"collect\"");
      let nearer = go(&project);
      project.write("chapters/collect.toml", &saga(&[step("Collect", "", &leaves("one"))]));
      project.write("chapters/round.toml", &saga(&[entry("b", "collect", &more)]));
      edited(&project, "saga = \"collect\"", "saga = \"round\"");
      let outside = go(&project);

      for run in [first, nearer, outside] {
        has(&run.text, held);
      }
      assert_eq!((ran(&project, "one"), project.lines("outer")), (false, 1));
    }
  }

  #[test]
  fn a_time_before_the_computer_s_first_second_has_passed_too() {
    let project = started(&[step("First", &until("1960-01-01 00:00"), &leaves("first"))]);

    let run = go(&project);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(ran(&project, "first"));
  }

  #[test]
  fn a_time_the_clocks_skip_in_spring_is_refused() {
    let project = Project::new();
    let zone = "CST6CDT,M3.2.0,M11.1.0";
    let start = |time: &str| {
      project.write("sagas/ship.toml", &saga(&[step("First", &until(time), PASS)]));
      Run::from(project.command(&["start", "ship"]).env("TZ", zone).output().unwrap())
    };

    let skipped = start("2027-03-14 02:30");
    let after = start("2027-03-14 03:30");

    assert_eq!((skipped.code, after.code), (2, 0), "{}{}", skipped.text, after.text);
    has(&skipped.text, "step 1 of sagas/ship.toml: not_before must be a date and time such as 2026-12-28 09:00\n");
  }

  #[test]
  fn a_sign_off_is_asked_and_a_review_starts_once_the_time_has_come() {
    let project = started(&[step("Review it", &until(FAR), REVIEW), step("Show it", &until(FAR), USER)]);

    go(&project);
    let reviews = project.lines("reviews.txt");
    edited(&project, &format!("{}\ncheck = {}", until(FAR), REVIEW), &format!("{}\ncheck = {}", until(PAST), REVIEW));
    let held = go(&project);
    let asked = project.requests();
    edited(&project, &until(FAR), &until(PAST));
    go(&project);

    assert_eq!((reviews, project.lines("reviews.txt")), (0, 1));
    has(&held.text, "Ship: waiting at step 2 of 2\n");
    assert_eq!((asked, project.requests(), project.state("ship").as_str()), (0, 1, "user"));
    let log = fs::read_to_string(project.root.join(".saga/history/ship.log")).unwrap();
    assert_eq!(log.matches("Step 2 waits for the user: sign-off: Show it").count(), 1, "{}", log);
  }

  #[test]
  fn a_time_saga_can_t_read_and_a_fix_with_one_are_refused() {
    let refused = |text: &str| {
      let project = Project::new();
      project.write("chapters/fix.toml", &saga(&[step("Fix it", &until(FAR), PASS)]));
      project.write("sagas/ship.toml", text);
      let run = project.saga(&["start", "ship"]);
      assert_eq!(run.code, 2, "{}", run.text);
      run.text
    };

    for time in [
      "",
      "tomorrow",
      "2026-12-28",
      "2026-12-28T09:00",
      "2026-12-28 9:00",
      "2026-12-28 09:00:00",
      "2026-02-30 09:00",
      "2026-13-01 09:00",
      "2026-12-28 24:00",
      "2026-12-28 09:60",
      "2026-12-2+ 09:00",
    ] {
      let said = refused(&saga(&[step("First", "", PASS), step("Second", &until(time), PASS)]));
      has(&said, "step 2 of sagas/ship.toml: not_before must be a date and time such as 2026-12-28 09:00\n");
    }
    let fixing = refused(&saga(&[step("Review it", "on_dirty = \"fix\"", REVIEW)]));
    has(&fixing, "the fix `Fix it` in chapters/fix.toml holds when or not_before, which a fix does not take\n");
    let milestone = refused(&format!("{}{}", saga(&[format!("\n[[step]]\nmilestone = \"One\"\n{}\n", until(FAR))]), step("First", "", PASS)));
    has(&milestone, "a milestone entry holds only its label\n");
  }
}

mod a_dead_or_unseen_run {
  use super::*;

  // One project for each gate that runs a command, with that gate running until `ok` is written.
  fn asking() -> Vec<(Project, Running, &'static str)> {
    let first = |more: &str| format!("version = 1\nname = \"Ship\"\n\n[[step]]\nprompt = \"First\"\n{}\n", more);
    let gates = [
      ("check", first(&format!("check = {{ gate = \"command_succeed\", run = \"{}\" }}", WAITS))),
      ("build", first("check = { gate = \"agent_build\", run = \"exit 0\" }")),
      ("when", first(&format!("when = \"{}\"\ncheck = {}", WAITS, PASS))),
    ];
    let begun = gates.map(|(gate, text)| {
      let project = Project::new();
      project.write("builder.sh", &format!("cat > build-brief.txt\n{}\n", WAITS));
      project.start("ship", &text);
      let running = project.spawn(&["go", "--saga", "ship"]);
      assert!(eventually(|| project.root.join("asking").exists()), "the {} never began", gate);
      (project, running, gate)
    });
    Vec::from(begun)
  }

  // Rewrites every pid saga recorded, as a process of another PID namespace finds them: naming nothing.
  fn unseen_pids(project: &Project) {
    for file in [".saga/state/ship.toml", ".saga/state/ship.runners"] {
      let text = fs::read_to_string(project.root.join(file)).unwrap();
      let lines: Vec<&str> = text.lines().map(|line| if line.starts_with("pid = ") { "pid = 4194305" } else { line }).collect();
      assert!(lines.contains(&"pid = 4194305"), "{}", text);
      project.write(file, &format!("{}\n", lines.join("\n")));
    }
  }

  #[test]
  fn status_tells_the_agent_to_go_once_the_run_of_a_gate_is_gone_and_changes_nothing() {
    for (project, mut running, gate) in asking() {
      has(&project.status("ship"), &format!("running: {}\n", gate));
      running.child.kill().unwrap();
      running.child.wait().unwrap();
      let state = || fs::read_to_string(project.root.join(".saga/state/ship.toml")).unwrap();
      let before = state();

      let status = project.saga(&["status", "--saga", "ship"]);

      assert_eq!((status.code, state() == before), (1, true), "{}", status.text);
      has(&status.text, "Ship: running step 1 of 1\n");
      lacks(&status.text, &format!("running: {}", gate));
      assert!(status.text.ends_with("next: run saga go\n"), "{}", status.text);
      project.write("ok", "");
      has(&project.saga(&["go"]).text, "Ship: complete\n");
    }
  }

  #[test]
  fn status_leaves_a_review_that_outlives_its_run_in_flight_until_its_reviewer_ends() {
    let project = shipping(&[("Judge it", REVIEW)]);
    project.write("slow", "");
    let mut running = project.spawn(&["go", "--saga", "ship"]);
    assert!(eventually(|| project.root.join("reviewing").exists()), "no reviewer started");
    running.child.kill().unwrap();
    running.child.wait().unwrap();

    let during = project.status("ship");
    project.remove("slow");

    has(&during, "running: review\n");
    assert!(during.ends_with("next: stop\n"), "{}", during);
    assert!(eventually(|| project.status("ship").ends_with("next: run saga go\n")), "{}", project.status("ship"));
  }

  #[test]
  fn a_command_that_cannot_see_the_pid_of_a_live_gate_leaves_it_running() {
    for (project, running, gate) in asking() {
      unseen_pids(&project);

      let status = project.status("ship");
      let end = project.saga(&["end", "--reason", "done", "ship"]);
      let stop = project.saga(&["stop", "--saga", "ship"]);
      project.write("ok", "");
      let ran = finished(running);

      has(&status, &format!("running: {}\n", gate));
      assert_eq!(end.code, 2, "{}", end.text);
      has(&end.text, &format!("a {} of step 1 is running; wait for it to finish\n", gate));
      has(&stop.text, &format!("Ship: pauses once the {} of step 1 finishes\n", gate));
      lacks(&format!("{}{}", ran.text, project.status("ship")), "interrupted");
    }
  }

  #[test]
  fn a_saga_that_cannot_be_read_is_not_ended_under_a_live_gate_whose_pid_is_unseen() {
    for (project, _running, gate) in asking() {
      unseen_pids(&project);
      let state = fs::read_to_string(project.root.join(".saga/state/ship.toml")).unwrap();
      project.write(".saga/state/ship.toml", "broken");

      let end = project.saga(&["end", "--reason", "broken", "ship"]);
      project.write(".saga/state/ship.toml", &state);
      project.write("ok", "");

      assert_eq!(end.code, 2, "{}: {}", gate, end.text);
      has(&end.text, "is running; wait for it to finish\n");
    }
  }
}

mod moved_sessions {
  use super::*;

  fn from(project: &Project, folder: &str, args: &[&str]) -> Run {
    finished(started(project, folder, args))
  }

  fn started(project: &Project, folder: &str, args: &[&str]) -> Running {
    fs::create_dir_all(project.root.join(folder)).unwrap();
    running(project.command(args).current_dir(project.root.join(folder)))
  }

  fn begin(project: &Project, folder: &str, saga: &str, steps: &[(&str, &str)], owner: &[&str]) {
    project.write(&format!("{}/sagas/{}.toml", folder, saga.to_lowercase()), &saga_of(saga, steps));
    let name = saga.to_lowercase();
    let words = [&["start"], owner, &[name.as_str()]].concat();
    let run = from(project, folder, &words);
    assert_eq!(run.code, 0, "{}", run.text);
  }

  fn place(project: &Project, folder: &str) -> String {
    format!("project: {}\n", fs::canonicalize(project.root.join(folder)).unwrap().display())
  }

  const MINE: &[&str] = &["--session", "s1"];

  const DRIVE: &[&str] = &["go", "--session", "s1"];

  const READ: &[&str] = &["status", "--session", "s1"];

  #[test]
  fn a_session_still_run_in_its_old_folder_drives_the_saga_of_its_new_one() {
    let project = Project::new();
    begin(&project, "old", "Old", &[("First", NEEDS_OK)], MINE);
    let told = from(&project, "old", DRIVE);
    begin(&project, "new", "New", &[("Pass", PASS), ("Second", NEEDS_OK)], MINE);

    let run = from(&project, "old", DRIVE);

    has(&told.text, "Old: stopped at step 1 of 1, for the agent\n");
    assert_eq!(run.code, 2, "{}", run.text);
    has(&run.text, &format!("{}New: stopped at step 2 of 2, for the agent\n", place(&project, "new")));
  }

  #[test]
  fn a_session_outside_every_project_drives_its_saga() {
    let project = Project::new();
    begin(&project, "new", "New", &[("First", NEEDS_OK)], MINE);

    let run = from(&project, "elsewhere", DRIVE);

    assert_eq!(run.code, 2, "{}", run.text);
    has(&run.text, &format!("{}New: stopped at step 1 of 1, for the agent\n", place(&project, "new")));
  }

  #[test]
  fn a_folder_inside_a_project_belongs_to_the_project() {
    let project = Project::new();
    begin(&project, "new", "New", &[("First", NEEDS_OK)], &[]);

    let run = from(&project, "new/src/deep", DRIVE);
    let read = from(&project, "new/src/deep", READ);

    assert_eq!(run.code, 2, "{}", run.text);
    has(&run.text, "New: stopped at step 1 of 1, for the agent\n");
    has(&read.text, "New: stopped at step 1 of 1, for the agent\n");
    lacks(&run.text, "project: ");
    assert!(!project.root.join("new/src/deep/.saga").exists());
  }

  #[test]
  fn a_saga_elsewhere_that_is_not_the_session_s_is_left_alone() {
    let project = Project::new();
    begin(&project, "free", "Free", &[("Pass", PASS), ("Second", NEEDS_OK)], &[]);
    begin(&project, "taken", "Taken", &[("Pass", PASS), ("Second", NEEDS_OK)], &["--session", "s2"]);

    let run = from(&project, "elsewhere", DRIVE);
    let read = from(&project, "elsewhere", READ);

    assert_eq!((run.code, run.text.as_str()), (0, ""));
    has(&read.text, "no saga is started");
    has(&from(&project, "free", &["status"]).text, "Free: running");
    has(&from(&project, "taken", &["status"]).text, "Taken: running");
    assert!(!project.root.join("elsewhere/.saga").exists());
  }

  #[test]
  fn an_accept_in_another_project_wakes_the_session() {
    let project = Project::new();
    begin(&project, "here", "Here", &[("Show it", USER)], MINE);
    begin(&project, "there", "There", &[("Show it", USER), ("After", NEEDS_OK)], MINE);
    let driver = started(&project, "here", DRIVE);
    assert!(eventually(|| driver.stdout.text().contains("waiting for the user\n")), "{}", driver.stdout.text());

    from(&project, "there", &["accept"]);
    let run = finished(driver);

    assert_eq!(run.code, 2, "{}", run.text);
    has(&run.text, &format!("{}There: stopped at step 2 of 2, for the agent\n", place(&project, "there")));
    lacks(&run.text, "Here: ");
  }

  #[test]
  fn a_saga_elsewhere_that_cannot_be_read_does_not_hold_up_the_one_here() {
    let project = Project::new();
    begin(&project, "broken", "Broken", &[("First", NEEDS_OK)], MINE);
    project.write("broken/sagas/broken.toml", "version = 1\nname = ");
    begin(&project, "here", "Here", &[("First", NEEDS_OK)], MINE);

    let run = from(&project, "here", DRIVE);
    let quiet = from(&project, "here", DRIVE);
    let read = from(&project, "here", READ);

    assert_eq!(run.code, 2, "{}", run.text);
    has(&run.text, "Here: stopped at step 1 of 1, for the agent\n");
    assert_eq!(quiet.code, 0, "{}", quiet.text);
    has(&read.text, "Here: stopped at step 1 of 1, for the agent\n");
    has(&read.text, &place(&project, "broken"));
  }

  #[test]
  fn a_session_reads_its_unfinished_sagas_in_every_project() {
    let project = Project::new();
    begin(&project, "done", "Done", &[("Pass", PASS)], MINE);
    from(&project, "done", &["go"]);
    begin(&project, "here", "Here", &[("First", NEEDS_OK)], MINE);
    begin(&project, "there", "There", &[("Show it", USER)], MINE);
    from(&project, "there", &["go"]);

    let here = from(&project, "here", READ);
    let outside = from(&project, "elsewhere", READ);

    assert_eq!(here.code, 1, "{}", here.text);
    has(&here.text, "Here: running");
    has(&here.text, &format!("\n\n{}There: ", place(&project, "there")));
    lacks(&here.text, "Done");
    has(&outside.text, &format!("{}Here: running", place(&project, "here")));
  }
}

mod a_pause_noticed {
  use super::*;
  use std::time::SystemTime;

  const QUIET: (i32, String) = (0, String::new());

  const WORDS: &str = "config-home/saga/prompts.toml";

  fn owned() -> Project {
    let project = Project::new();
    let own = |line: &str| {
      if line.starts_with("paused = ") {
        "paused = \"mauve {saga} | {step} | {since} | khaki\"\n".into()
      } else {
        format!("{line}\n")
      }
    };
    project.write(WORDS, &PROMPTS.lines().map(own).collect::<String>());
    project.write("sagas/ship.toml", &saga_of("Ship", &[("First", PASS), ("Build", NEEDS_OK)]));
    assert_eq!(project.saga(&["start", "--session", "s1", "ship"]).code, 0);
    project.saga(&["go", "--saga", "ship"]);
    project
  }

  fn finished_call(project: &Project, session: &str) -> (i32, String) {
    let run = project.saga(&["remind", "--session", session]);
    (run.code, run.text)
  }

  fn is_told(project: &Project) {
    let (code, text) = finished_call(project, "s1");
    let since = text.strip_prefix("mauve Ship | 2 | ").and_then(|rest| rest.strip_suffix(" | khaki\n")).unwrap_or_else(|| panic!("{text:?}"));
    assert_eq!(code, 0);
    let digits: String = since.chars().map(|one| if one.is_ascii_digit() { '0' } else { one }).collect();
    assert_eq!(digits, "0000-00-00 00:00");
  }

  // Dates the last line this many seconds back, and the pause an hour.
  fn last_told(project: &Project, seconds: u64) {
    let log = ".saga/history/ship.log";
    let hour_ago = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_millis() - 60 * 60_000;
    let dated = |line: &str| {
      let fields: Vec<&str> = line.splitn(4, ' ').collect();
      format!("{} {} {} {}\n", fields[0], fields[1], hour_ago, fields[3])
    };
    let text = fs::read_to_string(project.root.join(log)).unwrap();
    project.write(log, &text.lines().map(dated).collect::<String>());
    let root = fs::canonicalize(&project.root).unwrap();
    let kept = project.root.join("state-home/saga").join(root.strip_prefix("/").unwrap()).join("reminded-paused/ship");
    fs::File::options().write(true).open(kept).unwrap().set_modified(SystemTime::now() - Duration::from_secs(seconds)).unwrap();
  }

  #[test]
  fn a_working_agent_reads_one_line_after_the_pause_and_one_each_half_hour() {
    let project = owned();
    assert_eq!(finished_call(&project, "s1"), QUIET);

    project.saga(&["stop"]);
    is_told(&project);
    assert_eq!(finished_call(&project, "s1"), QUIET);
    last_told(&project, 30 * 60 - 20);
    assert_eq!(finished_call(&project, "s1"), QUIET);
    last_told(&project, 30 * 60);
    is_told(&project);
    assert_eq!(finished_call(&project, "s1"), QUIET);
  }

  #[test]
  fn a_saga_that_goes_on_is_quiet_and_its_next_pause_is_told_at_once() {
    let project = owned();
    project.saga(&["stop"]);
    is_told(&project);

    project.saga(&["go", "--saga", "ship"]);
    assert_eq!(finished_call(&project, "s1"), QUIET);
    std::thread::sleep(Duration::from_millis(20));
    project.saga(&["stop"]);

    is_told(&project);
  }

  #[test]
  fn a_pause_that_waits_for_a_review_to_end_is_told_once_it_takes_hold() {
    let project = owned();
    project.write("sagas/ship.toml", &saga_of("Ship", &[("First", PASS), ("Review it", REVIEW), ("After", PASS)]));
    project.write("slow", "");
    let child = project.spawn(&["go", "--saga", "ship"]);
    assert!(eventually(|| project.root.join("reviewing").exists()));
    finished(project.spawn(&["stop"]));

    let during = finished_call(&project, "s1");
    project.remove("slow");
    finished(child);
    let after = finished_call(&project, "s1");

    assert_eq!(during, QUIET);
    assert_eq!(project.state("ship"), "paused");
    has(&after.1, "mauve Ship | 3 | ");
  }

  #[test]
  fn a_text_of_two_lines_is_refused() {
    let project = owned();
    let text = fs::read_to_string(project.root.join(WORDS)).unwrap();
    project.write(WORDS, &text.replace("paused = \"mauve", "paused = \"first\\nmauve"));
    project.saga(&["stop"]);

    let (code, said) = finished_call(&project, "s1");

    assert_eq!(code, 2, "{said}");
    has(&said, "prompts.toml: agent.reminder.paused holds a newline, which must stay one line");
    lacks(&said, "mauve");
  }

  #[test]
  fn a_stop_by_the_user_is_told_too() {
    let project = owned();
    project.saga(&["stop", "--hold"]);

    is_told(&project);
  }

  #[test]
  fn another_session_and_a_question_for_the_user_get_no_line() {
    let project = owned();
    project.saga(&["stop"]);
    let asking = Project::new();
    asking.write("sagas/ship.toml", &saga_of("Ship", &[("Show it", USER)]));
    asking.saga(&["start", "--session", "s1", "ship"]);

    assert_eq!(finished_call(&project, "s2"), QUIET);
    assert_eq!(asking.state("ship"), "user");
    assert_eq!(finished_call(&asking, "s1"), QUIET);
  }

  #[test]
  fn a_saga_no_session_owns_tells_nobody() {
    let project = shipping(&[("Build", NEEDS_OK)]);
    project.saga(&["stop"]);

    assert_eq!(finished_call(&project, "s1"), QUIET);
  }

  #[test]
  fn a_session_that_works_in_another_folder_is_told_all_the_same() {
    let project = owned();
    project.saga(&["stop"]);

    let run = project.command(&["remind", "--session", "s1"]).current_dir("/").output().unwrap();

    has(&String::from_utf8_lossy(&run.stdout), "mauve Ship | 2 | ");
  }

  #[test]
  fn a_missing_text_is_named_once_and_a_bad_session_is_refused() {
    let project = owned();
    project.saga(&["stop"]);
    let words = project.root.join(WORDS);
    let text = fs::read_to_string(&words).unwrap();
    let without: String = text.lines().filter(|line| !line.starts_with("paused = ")).map(|line| format!("{line}\n")).collect();
    fs::write(&words, without).unwrap();

    let (code, said) = finished_call(&project, "s1");
    let (again, bad) = (finished_call(&project, "s1"), finished_call(&project, "a b"));

    assert_eq!(code, 2);
    has(&said, "prompts.toml has no agent.reminder.paused");
    assert_eq!(again, QUIET);
    assert_eq!(bad.0, 2);
    has(&bad.1, "--session takes an id of letters, digits and dashes");
  }

  #[test]
  fn tools_that_end_at_once_read_one_line_between_them() {
    let project = owned();
    project.saga(&["stop"]);

    for _ in 0..20 {
      let calls: Vec<Running> = (0..8).map(|_| project.spawn(&["remind", "--session", "s1"])).collect();
      let told: String = calls.into_iter().map(|call| finished(call).text).collect();

      assert_eq!(told.matches("mauve").count(), 1, "{told}");
      last_told(&project, 31 * 60);
    }
  }

  #[test]
  fn neither_the_pause_nor_its_line_wakes_a_resting_agent() {
    let project = Project::new();
    project.write(".saga/config.toml", "[saga]\nhooks.remind = \"touch woken\"\n");
    project.write("sagas/ship.toml", &saga_of("Ship", &[("Build", NEEDS_OK)]));
    project.saga(&["start", "--session", "s1", "ship"]);
    assert_eq!(finished(project.spawn(&["go", "--session", "s1"])).code, 2);
    let mut driver = project.spawn(&["go", "--session", "s1"]);

    project.saga(&["stop"]);
    assert_eq!(finished_call(&project, "s1").0, 0);
    std::thread::sleep(Duration::from_millis(500));

    let ended = driver.child.try_wait().unwrap();
    assert!(ended.is_none_or(|status| status.success()), "{}", driver.stderr.text());
    assert_eq!(driver.stderr.text(), "");
    assert!(!project.root.join("woken").exists());
  }
}

mod a_reminder {
  use super::*;
  use std::os::unix::fs::OpenOptionsExt;
  use std::time::SystemTime;

  const HOOK: &str = r#"hooks.remind = "{ echo \"$SAGA_NAME for $SAGA_SESSION\"; cat; } >> told""#;
  const LASTS: &str = "touch began; while [ ! -f a.txt ]; do sleep 0.05; done; echo yes";
  const WAITS: &str = r#"{ gate = "file_exists", path = "a.txt" }"#;

  fn configure(project: &Project, lines: &str) {
    project.write(".saga/config.toml", &format!("[saga]\nhooks.read = \"sh reviewer.sh\"\n{}\n", lines));
  }

  // Dates the saga's start this many minutes back.
  fn began(project: &Project, minutes: u128) {
    let path = ".saga/state/ship.toml";
    let text = fs::read_to_string(project.root.join(path)).unwrap();
    let run = text.lines().find(|line| line.starts_with("run = ")).unwrap();
    project.write(path, &text.replace(run, &format!("run = {}", (now() - minutes * 60_000) * 1_000_000)));
  }

  // Dates all of the saga's history this many minutes back, or its start while it has none.
  fn moved(project: &Project, minutes: u64) {
    let path = ".saga/history/ship.log";
    if !project.root.join(path).exists() {
      return began(project, u128::from(minutes));
    }
    let at = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_millis() - u128::from(minutes) * 60_000;
    let text = fs::read_to_string(project.root.join(path)).unwrap();
    let dated = |line: &str| {
      let fields: Vec<&str> = line.splitn(4, ' ').collect();
      format!("{} {} {} {}\n", fields[0], fields[1], at, fields[3])
    };
    project.write(path, &text.lines().map(dated).collect::<String>());
  }

  // A saga of session s1 that waits for its agent and last moved this many minutes ago.
  fn standing(steps: &str, minutes: u64) -> Project {
    let project = Project::new();
    configure(&project, HOOK);
    project.write("sagas/ship.toml", &format!("version = 1\nname = \"Ship\"\n{}", steps));
    assert_eq!(project.saga(&["start", "--session", "s1", "ship"]).code, 0);
    project.saga(&["go", "--saga", "ship"]);
    moved(&project, minutes);
    project
  }

  fn step(more: &str) -> String {
    format!("\n[[step]]\nprompt = \"Write it\"\n{}\n", more)
  }

  fn writing() -> String {
    step(&format!("check = {}", WAITS))
  }

  fn remind(project: &Project) -> (i32, String) {
    let run = project.saga(&["remind"]);
    (run.code, run.text)
  }

  fn told(project: &Project) -> String {
    fs::read_to_string(project.root.join("told")).unwrap_or_default()
  }

  // Dates the last reminder this many minutes back.
  fn last_sent(project: &Project, minutes: u64) {
    let at = SystemTime::now() - Duration::from_secs(minutes * 60);
    fs::File::options().write(true).open(kept(project, "reminded/ship")).unwrap().set_modified(at).unwrap();
  }

  // A file in the folder where saga keeps what belongs to this project.
  fn kept(project: &Project, name: &str) -> PathBuf {
    let root = fs::canonicalize(&project.root).unwrap();
    project.root.join("state-home/saga").join(root.strip_prefix("/").unwrap()).join(name)
  }

  fn reminders(project: &Project) -> usize {
    told(project).matches("ship for s1\n").count()
  }

  fn nothing() -> (i32, String) {
    (0, String::new())
  }

  fn sent() -> (i32, String) {
    (0, String::from("reminded: ship\n"))
  }

  #[test]
  fn a_saga_that_stood_still_for_an_hour_runs_the_hook_with_what_it_waits_for() {
    let project = standing(&writing(), 61);

    let run = remind(&project);

    let status = project.saga(&["status", "--saga", "ship"]).text;
    assert_eq!(run, sent());
    assert_eq!(told(&project), format!("ship for s1\nShip has not moved for 61 minutes\n\n{}", status));
    has(&status, "Ship: stopped at step 1 of 1, for the agent\n");
  }

  #[test]
  fn a_saga_that_never_moved_counts_from_its_start() {
    let project = Project::new();
    configure(&project, HOOK);
    project.start("ship", &format!("version = 1\nname = \"Ship\"\n{}", writing()));
    let just_started = remind(&project);

    began(&project, 61);

    assert_eq!((just_started, remind(&project)), (nothing(), sent()));
  }

  #[test]
  fn before_the_hour_is_over_nothing_runs() {
    let project = standing(&writing(), 58);

    assert_eq!((remind(&project), told(&project).as_str()), (nothing(), ""));
  }

  #[test]
  fn the_next_reminder_comes_after_another_hour_without_movement() {
    let project = standing(&writing(), 200);

    let runs = [remind(&project), remind(&project)];
    last_sent(&project, 61);
    let later = remind(&project);

    assert_eq!((runs, later, reminders(&project)), ([sent(), nothing()], sent(), 2));
  }

  #[test]
  fn the_time_is_a_setting() {
    let project = standing(&writing(), 6);
    let before = remind(&project);

    configure(&project, &format!("remind_after = 5\n{}", HOOK));

    assert_eq!((before, remind(&project)), (nothing(), sent()));
    for wrong in ["0", "\"1h\"", "1.5"] {
      configure(&project, &format!("remind_after = {}\n{}", wrong, HOOK));
      let (code, text) = remind(&project);
      assert_eq!(code, 2, "{}", text);
      has(&text, "saga.remind_after is not a whole number of at least 1");
    }
  }

  #[test]
  fn an_edited_saga_is_no_movement_and_an_ended_check_is() {
    let project = standing(&writing(), 90);
    let text = history(&project);
    let last: Vec<&str> = text.lines().last().unwrap().split(' ').collect();
    let next = last[1].parse::<usize>().unwrap() + 1;
    project.write(".saga/history/ship.log", &format!("{}{} {} {} Took the edited saga: step 1 changed\n", text, last[0], next, now()));
    let after_an_edit = remind(&project);

    project.write(".saga/history/ship.log", &text);
    fs::remove_dir_all(project.root.join("state-home/saga")).unwrap();
    project.saga(&["go", "--saga", "ship"]);

    assert_eq!((after_an_edit, remind(&project)), (sent(), nothing()));
  }

  fn history(project: &Project) -> String {
    fs::read_to_string(project.root.join(".saga/history/ship.log")).unwrap()
  }

  fn now() -> u128 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_millis()
  }

  // A saga whose step runs a command that lasts until a.txt is there, begun this many minutes ago.
  fn running_for(steps: &str, minutes: u64) -> (Project, Running) {
    let project = Project::new();
    configure(&project, HOOK);
    project.start("ship", &format!("version = 1\nname = \"Ship\"\n{}", steps));
    let running = project.spawn(&["go", "--saga", "ship"]);
    let path = ".saga/state/ship.toml";
    let recorded = || fs::read_to_string(project.root.join(path)).is_ok_and(|text| text.contains("\nstarted = "));
    assert!(eventually(|| project.root.join("began").exists() && recorded()));
    moved(&project, 90);
    let text = fs::read_to_string(project.root.join(path)).unwrap();
    let began = now() - u128::from(minutes) * 60_000;
    let dated: String = text.lines().map(|line| if line.starts_with("started = ") { format!("started = {}\n", began) } else { format!("{}\n", line) }).collect();
    assert!(dated.contains(&format!("started = {}\n", began)), "{}", text);
    project.write(path, &dated);
    (project, running)
  }

  #[test]
  fn a_check_that_just_started_is_movement_and_one_that_hangs_is_not() {
    let steps = step(&format!("check = {{ gate = \"command_succeed\", run = \"{}\" }}", LASTS));

    let runs = [58, 61].map(|minutes| {
      let (project, running) = running_for(&steps, minutes);
      let run = remind(&project);
      project.write("a.txt", "");
      finished(running);
      run
    });

    assert_eq!(runs, [nothing(), sent()]);
  }

  #[test]
  fn a_when_that_still_runs_gets_none_and_a_failed_one_does() {
    let (project, running) = running_for(&step(&format!("when = \"{}\"\ncheck = {}", LASTS, WAITS)), 90);
    let run = remind(&project);
    project.write("a.txt", "");
    finished(running);
    let failed = standing(&step(&format!("when = \"exit 1\"\ncheck = {}", WAITS)), 90);

    assert_eq!((run, remind(&failed)), (nothing(), sent()));
  }

  #[test]
  fn two_windows_never_send_the_same_reminder() {
    let project = standing(&writing(), 90);
    configure(&project, "hooks.remind = \"echo sent >> told; while [ ! -f done ]; do sleep 0.05; done\"");
    let first = project.spawn(&["remind"]);
    assert!(eventually(|| project.root.join("told").exists()));

    let second = remind(&project);
    project.write("done", "");

    assert_eq!(finished(first).code, 0);
    assert_eq!((second, project.lines("told")), (nothing(), 1));
  }

  // The owner's file is a pipe here, so saga stands still at the moment it reads whose saga it is.
  #[test]
  fn no_other_session_can_take_the_saga_between_its_status_and_its_owner() {
    let project = standing(&writing(), 90);
    let owner = kept(&project, "owners/ship");
    fs::remove_file(&owner).unwrap();
    assert!(Command::new("mkfifo").arg(&owner).status().unwrap().success());
    let running = project.spawn(&["remind"]);

    // Opened this way a pipe that nobody reads yet is an error, and no wait without end.
    let mut opened = None;
    let asked = eventually(|| {
      opened = fs::File::options().write(true).custom_flags(libc::O_NONBLOCK).open(&owner).ok();
      opened.is_some()
    });
    assert!(asked, "saga never read whose saga it is");
    let mut answer = opened.unwrap();
    let held = fs::File::open(project.root.join(".saga/lock")).unwrap().try_lock().is_err();
    answer.write_all(b"s1").unwrap();
    drop(answer);

    let run = finished(running);
    assert_eq!((held, run.code, reminders(&project)), (true, 0, 1), "{}", run.text);
  }

  #[test]
  fn what_the_hook_prints_is_never_read() {
    let project = standing(&writing(), 90);
    configure(&project, "hooks.remind = \"printf '\\\\377'\"");

    assert_eq!(remind(&project), sent());
  }

  #[test]
  fn a_saga_that_waits_on_purpose_gets_none() {
    let asks = step("check = { gate = \"user_review\" }");
    let date = step(&format!("not_before = \"2999-01-01 00:00\"\ncheck = {}", WAITS));
    let mut waiting = vec![standing(&asks, 90), standing(&date, 90)];
    for stop in [vec!["stop", "--saga", "ship"], vec!["stop", "--saga", "ship", "--hold"]] {
      let project = standing(&writing(), 90);
      assert_eq!(project.saga(&stop).code, 0);
      moved(&project, 90);
      waiting.push(project);
    }
    let complete = standing(&writing(), 90);
    complete.write("a.txt", "");
    complete.saga(&["go", "--saga", "ship"]);
    moved(&complete, 90);
    waiting.push(complete);

    let runs: Vec<(i32, String)> = waiting.iter().map(remind).collect();

    assert_eq!(runs, vec![nothing(); 5]);
    assert!(waiting.iter().all(|project| told(project).is_empty()));
  }

  #[test]
  fn without_the_hook_nothing_runs() {
    let project = standing(&writing(), 90);
    configure(&project, "");

    assert_eq!(remind(&project), nothing());
  }

  #[test]
  fn a_hook_that_fails_is_named_and_tried_again_an_hour_later() {
    let project = standing(&writing(), 90);
    configure(&project, "hooks.remind = \"echo no such session >&2; exit 3\"");

    let failed = remind(&project);
    let at_once = remind(&project);
    last_sent(&project, 61);
    let later = remind(&project);

    assert_eq!((failed.0, at_once), (2, nothing()), "{}", failed.1);
    has(&failed.1, "saga.hooks.remind failed for ship: exited 3: no such session");
    assert_eq!(later, failed);
  }
}

mod after_an_agents_run {
  use super::*;

  const BUILD: &str = r#"{ gate = "agent_build", run = "exit 0" }"#;
  const KEEPS: &str = "cat >> after.txt";

  // What a hook wrote before its line, then the step, the hook and whether the step passed.
  type Call = (String, u64, String, bool);

  fn configure(project: &Project, after: &str) {
    let agents = "read = \"sh reviewer.sh\"\nwrite = \"sh builder.sh\"\n";
    project.write("after.sh", &format!("{}\n", after));
    project.write(".saga/config.toml", &format!("[saga.hooks]\n{}after_read = \"sh after.sh\"\nafter_write = \"sh after.sh\"\n", agents));
  }

  fn hooked(steps: &[(&str, &str)], after: &str) -> Project {
    let project = shipping(steps);
    configure(&project, after);
    project
  }

  fn call(before: &str, step: u64, hook: &str, passed: bool) -> Call {
    (String::from(before), step, String::from(hook), passed)
  }

  fn calls(project: &Project) -> Vec<Call> {
    let text = fs::read_to_string(project.root.join("after.txt")).unwrap_or_default();
    let root = fs::canonicalize(&project.root).unwrap();
    let whole = text.split_inclusive('\n').filter(|line| line.ends_with('\n'));
    let read = |line: &str| {
      let (before, json) = line.split_at(line.find('{').unwrap());
      let told: serde_json::Value = serde_json::from_str(json).unwrap();
      let (step, hook, passed) = (told["step"].as_u64().unwrap(), told["hook"].as_str().unwrap(), told["passed"].as_bool().unwrap());
      assert_eq!(told, serde_json::json!({"project": root.to_str().unwrap(), "saga": "ship", "step": step, "hook": hook, "passed": passed}));
      call(before.trim(), step, hook, passed)
    };
    whole.map(read).collect()
  }

  // Gives a hook that ran once too often the time to show it.
  fn told_once(project: &Project, wanted: &[Call]) {
    assert!(eventually(|| calls(project) == wanted), "{:?}", calls(project));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(calls(project), wanted);
  }

  fn history(project: &Project) -> Vec<String> {
    let text = fs::read_to_string(project.root.join(".saga/history/ship.log")).unwrap_or_default();
    text.lines().map(|line| String::from(line.splitn(4, ' ').last().unwrap())).collect()
  }

  fn state_folder(project: &Project) -> PathBuf {
    let root = fs::canonicalize(&project.root).unwrap();
    project.root.join("state-home/saga").join(root.strip_prefix("/").unwrap())
  }

  fn agents_run(project: &Project) -> usize {
    project.lines("reviews.txt") + project.lines("builds.txt")
  }

  #[test]
  fn each_agent_has_its_own_hook_which_learns_the_run_once_and_a_check_has_none() {
    let project = shipping(&[("Check it", PASS), ("Build it", BUILD), ("Review it", REVIEW)]);
    project.write(
      ".saga/config.toml",
      r#"[saga.hooks]
read = "sh reviewer.sh"
write = "sh builder.sh"
after_read = "{ printf \"reviewed $MARK \"; cat; } >> after.txt"
after_write = "{ printf \"built $MARK \"; cat; } >> after.txt"
"#,
    );

    let go = Run::from(project.command(&["go"]).env("MARK", "here").output().unwrap());

    assert_eq!(go.code, 0, "{}", go.text);
    told_once(&project, &[call("built here", 2, "write", true), call("reviewed here", 3, "read", true)]);
  }

  #[test]
  fn the_line_is_json_whatever_the_folder_is_called() {
    let project = Project::named(&format!("saga-stop-go-{} \"quoted\" \\ it's", std::process::id()));
    project.start("ship", &saga_of("Ship", &[("Review it", REVIEW)]));
    configure(&project, KEEPS);

    project.saga(&["go"]);

    told_once(&project, &[call("", 1, "read", true)]);
  }

  #[test]
  fn a_run_that_passed_nothing_is_told_too() {
    let failing = r#"{ gate = "agent_build", run = "exit 1" }"#;
    let ends: [(&str, &str, &str, &str); 4] = [
      ("read", REVIEW, "reviewer.sh", "cat > brief.txt; exit 1"),
      ("read", REVIEW, "reviewer.sh", "cat > brief.txt; echo no answer"),
      ("write", failing, "builder.sh", "cat > build-brief.txt"),
      ("write", failing, "builder.sh", "cat > build-brief.txt; exit 1"),
    ];
    for (hook, check, script, agent) in ends {
      let project = hooked(&[("First", check)], KEEPS);
      project.write(script, agent);

      assert_ne!(project.saga(&["go"]).code, 0);

      told_once(&project, &[call("", 1, hook, false)]);
    }
  }

  #[test]
  fn each_round_of_a_review_is_a_run() {
    let project = hooked(&[("Review it", REVIEW)], KEEPS);
    project.rejects(&["wrong"]);
    project.saga(&["go"]);
    project.remove("answer");

    project.saga(&["go"]);

    told_once(&project, &[call("", 1, "read", false), call("", 1, "read", true)]);
  }

  #[test]
  fn a_review_sent_back_for_a_quote_is_still_one_run() {
    let project = hooked(&[("Review it", REVIEW)], KEEPS);
    project.rejects(&["wrong"]);
    let answer = fs::read_to_string(project.root.join("answer")).unwrap();
    project.write("resent", &answer);
    project.write("answer", &answer.replace("a quoted line", "a line of no file"));

    project.saga(&["go"]);

    assert!(project.root.join("sent-back.txt").exists());
    told_once(&project, &[call("", 1, "read", false)]);
  }

  #[test]
  fn a_review_whose_saga_go_was_stopped_is_told_once_it_counts() {
    let project = hooked(&[("Review it", REVIEW)], KEEPS);
    project.write("slow", "");
    let mut running = project.spawn(&["go", "--saga", "ship"]);
    assert!(eventually(|| project.root.join("reviewing").exists()), "no reviewer started");
    running.child.kill().unwrap();
    running.child.wait().unwrap();
    project.remove("slow");
    assert!(eventually(|| project.status("ship").ends_with("next: run saga go\n")), "{}", project.status("ship"));

    let go = project.saga(&["go"]);

    assert_eq!(go.code, 0, "{}", go.text);
    told_once(&project, &[call("", 1, "read", true)]);
  }

  #[test]
  fn a_build_whose_saga_go_was_stopped_is_told_before_the_next_begins() {
    let slow = format!("echo hook begins >> order\nsleep 0.5\necho hook ends >> order\n{}", KEEPS);
    let project = hooked(&[("Build it", BUILD)], &slow);
    project.write("builder.sh", &format!("cat > build-brief.txt\n{}\n", WAITS));
    let mut running = project.spawn(&["go", "--saga", "ship"]);
    assert!(eventually(|| project.root.join("asking").exists()), "no builder started");
    running.child.kill().unwrap();
    running.child.wait().unwrap();
    project.write("builder.sh", "cat > build-brief.txt\necho builder >> order\n");

    let go = project.saga(&["go"]);

    assert_eq!(go.code, 0, "{}", go.text);
    told_once(&project, &[call("", 1, "write", false), call("", 1, "write", true)]);
    let order = fs::read_to_string(project.root.join("order")).unwrap();
    assert_eq!(order, "hook begins\nhook ends\nbuilder\nhook begins\nhook ends\n");
  }

  #[test]
  fn after_either_agent_saga_go_answers_at_once_and_only_the_next_agent_in_the_project_waits() {
    for (before, next) in [(REVIEW, REVIEW), (REVIEW, BUILD), (BUILD, REVIEW), (BUILD, BUILD)] {
      let project = hooked(&[("First", before), ("Then", r#"{ gate = "command_succeed", run = "test -f more" }"#)], WAITS);
      project.start("other", &saga_of("Other", &[("Check it", PASS), ("Next", next)]));
      let elsewhere = shipping(&[("Next", next)]);

      let go = project.saga(&["go", "--saga", "ship"]);
      assert_eq!(go.code, 2, "{}", go.text);
      assert!(eventually(|| project.root.join("asking").exists()), "no hook ran");
      let waiting = project.spawn(&["go", "--saga", "other"]);
      let reached = || fs::read_to_string(project.root.join(".saga/history/other.log")).is_ok_and(|log| log.contains("Step 1 passed"));
      assert!(eventually(reached), "the other saga never came to its agent");
      let beside = Run::from(elsewhere.command(&["go"]).env("XDG_STATE_HOME", project.root.join("state-home")).output().unwrap());
      project.write("more", "");
      let checked = project.saga(&["go", "--saga", "ship"]);
      std::thread::sleep(Duration::from_millis(300));

      assert_eq!((beside.code, agents_run(&elsewhere)), (0, 1), "{}", beside.text);
      assert_eq!((checked.code, agents_run(&project)), (0, 1), "{}", checked.text);
      project.write("ok", "");
      let waited = finished(waiting);
      assert_eq!((waited.code, agents_run(&project)), (0, 2), "{}", waited.text);
    }
  }

  // The builder's log is begun between the look for a hook and its start, so holding the log's lock keeps it there.
  #[test]
  fn a_builder_waits_for_a_hook_that_began_after_the_look_for_one() {
    let project = hooked(&[("Review it", REVIEW)], WAITS);
    project.start("other", &saga_of("Other", &[("Build it", BUILD)]));
    fs::create_dir_all(project.root.join(".saga/agents")).unwrap();
    let held = fs::File::create(project.root.join(".saga/agents/other.lock")).unwrap();
    held.lock().unwrap();
    let building = project.spawn(&["go", "--saga", "other"]);
    assert!(eventually(|| project.status("other").contains("running step 1")), "{}", project.status("other"));
    let go = project.saga(&["go", "--saga", "ship"]);
    assert_eq!(go.code, 0, "{}", go.text);
    assert!(eventually(|| project.root.join("asking").exists()), "no hook ran");

    drop(held);
    std::thread::sleep(Duration::from_millis(500));
    let during = project.lines("builds.txt");
    project.write("ok", "");
    let built = finished(building);

    assert_eq!((during, built.code, project.lines("builds.txt")), (0, 0, 1), "{}", built.text);
  }

  #[test]
  fn a_build_already_under_way_in_another_saga_goes_on_beside_a_hook() {
    let project = hooked(&[("Review it", REVIEW)], WAITS);
    project.start("other", &saga_of("Other", &[("Build it", BUILD)]));
    project.write("builder.sh", "cat > build-brief.txt\ntouch building\nwhile [ -f building ] && [ ! -f done ]; do sleep 0.05; done\n");
    let building = project.spawn(&["go", "--saga", "other"]);
    assert!(eventually(|| project.root.join("building").exists()), "no builder started");

    let reviewing = project.spawn(&["go", "--saga", "ship"]);
    let hooked = eventually(|| project.root.join("asking").exists());
    project.write("done", "");
    let built = finished(building);
    let held = !project.root.join("ok").exists();
    project.write("ok", "");

    assert!(hooked, "the hook waited for the builder");
    assert_eq!((built.code, held, finished(reviewing).code), (0, true, 0), "{}", built.text);
  }

  // The same answer in a project whose hook has ended shows when this one would have started its review.
  #[test]
  fn an_answer_to_findings_waits_for_the_hook_too() {
    let rejected = |after: &str| {
      let project = hooked(&[("Review it", REVIEW)], after);
      project.rejects(&["wrong"]);
      project.saga(&["go"]);
      project.remove("answer");
      project
    };
    let (project, free) = (rejected(WAITS), rejected("true"));
    assert!(eventually(|| project.root.join("asking").exists()), "no hook ran");

    let again = project.spawn(&["go"]);
    assert_eq!(free.saga(&["go"]).code, 0);
    std::thread::sleep(Duration::from_millis(500));
    let during = project.lines("reviews.txt");
    project.write("ok", "");
    let again = finished(again);

    assert_eq!((during, again.code, project.lines("reviews.txt")), (1, 0, 2), "{}", again.text);
  }

  #[test]
  fn a_hook_that_fails_is_one_line_in_the_log_and_changes_no_step() {
    let project = hooked(&[("Review it", REVIEW)], "echo noise; echo no room >&2; echo more >&2; exit 3");
    let failed = || -> Vec<String> { history(&project).into_iter().filter(|line| line.contains("after_")).collect() };

    let go = project.saga(&["go"]);

    assert_eq!(go.code, 0, "{}", go.text);
    lacks(&go.text, "noise");
    assert!(eventually(|| !failed().is_empty()), "{:?}", history(&project));
    assert_eq!(failed(), ["saga.hooks.after_read failed after step 1: exited 3: no room"]);
    has(&project.status("ship"), "Ship: complete\n");
  }

  #[test]
  fn a_hook_that_cannot_be_started_is_a_warning_and_changes_no_step() {
    let project = hooked(&[("Review it", REVIEW)], KEEPS);
    fs::create_dir_all(state_folder(&project).join("after-run.lock")).unwrap();

    let go = project.saga(&["go"]);

    assert_eq!(go.code, 0, "{}", go.text);
    has(&go.text, "saga.hooks.after_read could not be started: cannot open ");
    has(&go.text, "Ship: complete\n");
    assert!(calls(&project).is_empty());
  }

  // Runs the hook as saga does in the background, with one second to run.
  #[test]
  fn a_hook_out_of_time_is_one_line_in_the_log_and_lets_the_next_agent_go() {
    let project = shipping(&[("Review it", REVIEW)]);
    let second = include_str!("../../../library/rules.toml").replace("after_hook_limit = \"10m\"", "after_hook_limit = \"1s\"");
    project.write("config-home/saga/config.toml", &second);
    let folder = state_folder(&project);
    fs::create_dir_all(&folder).unwrap();
    let held = fs::File::create(folder.join("after-run.lock")).unwrap();
    held.lock_shared().unwrap();
    let line = r#"{"project":"/p","saga":"Ship","step":1,"hook":"hooks.read","passed":true}"#;
    let hangs = "touch began; while [ -f began ]; do sleep 0.05; done";
    // The command itself goes at once, since it holds the lock for as long as it is kept.
    let mut hook = project
      .command(&["after-run", "ship", "1", "hooks.after_read", hangs, line])
      .stdin(Stdio::null())
      .stdout(held)
      .stderr(Stdio::null())
      .spawn()
      .unwrap();
    assert!(eventually(|| project.root.join("began").exists()), "the hook never began");

    let go = project.saga(&["go"]);
    hook.wait().unwrap();

    assert_eq!((go.code, project.lines("reviews.txt")), (0, 1), "{}", go.text);
    let log = history(&project);
    let told: Vec<&String> = log.iter().filter(|line| line.contains("after_") || line.starts_with("Step 1 passed")).collect();
    assert_eq!(told, ["saga.hooks.after_read failed after step 1: timed out", "Step 1 passed: Review it"]);
  }

  #[test]
  fn ending_its_saga_stops_it() {
    let project = hooked(&[("Review it", REVIEW)], &format!("echo $$ > hook.part\nmv hook.part hook\n{}", WAITS));
    let alive = |pid: &str| Command::new("kill").args(["-0", pid]).stderr(Stdio::null()).status().unwrap().success();
    project.saga(&["go"]);
    assert!(eventually(|| project.root.join("hook").exists()), "no hook ran");
    let hook = fs::read_to_string(project.root.join("hook")).unwrap();
    assert!(alive(hook.trim()));

    let end = project.saga(&["end", "--reason", "done", "ship"]);

    assert_eq!(end.code, 0, "{}", end.text);
    assert!(eventually(|| !alive(hook.trim())), "the hook still runs");
  }

  #[test]
  fn the_global_config_sets_them_for_every_project_and_a_block_for_one() {
    let writes = |who: &str| format!("\"{{ printf '{} '; cat; }} >> after.txt\"", who);
    let every = format!("[saga.hooks]\nafter_read = {}\nafter_write = {}\n", writes("every"), writes("every"));
    for (block, built, reviewed) in [("", "every", "every"), ("after_read", "every", "one"), ("after_write", "one", "every")] {
      let project = shipping(&[("Build it", BUILD), ("Review it", REVIEW)]);
      let root = fs::canonicalize(&project.root).unwrap();
      let one = if block.is_empty() {
        String::new()
      } else {
        format!("[project.\"{}\".saga.hooks]\n{} = {}\n", root.display(), block, writes("one"))
      };
      project.write("config-home/saga/config.toml", &format!("{}\n{}", every, one));

      project.saga(&["go"]);

      told_once(&project, &[call(built, 1, "write", true), call(reviewed, 2, "read", true)]);
    }
  }

  #[test]
  fn each_takes_a_command_and_no_other_name_is_a_hook() {
    let project = shipping(&[("Review it", REVIEW)]);
    let refused = [
      ("after_read = 5", "saga.hooks.after_read is not a command"),
      ("after_write = { name = \"A\", run = \"true\" }", "saga.hooks.after_write is not a command"),
      ("before_read = \"true\"", "saga.hooks.before_read is not a hook"),
      ("before_write = \"true\"", "saga.hooks.before_write is not a hook"),
      ("after_wirte = \"true\"", "saga.hooks.after_wirte is not a hook"),
      ("after_issues = \"true\"", "saga.hooks.after_issues is not a hook"),
    ];
    for (set, why) in refused {
      project.write(".saga/config.toml", &format!("[saga.hooks]\nread = \"sh reviewer.sh\"\n{}\n", set));

      let go = project.saga(&["go"]);

      assert_eq!(go.code, 2, "{}", go.text);
      has(&go.text, why);
    }
  }
}

mod points {
  use super::*;

  const POINTS: &str = r#"{ gate = "agent_review", answers = ["Correctness", "Security", "Tests"] }"#;

  // Keeps each brief in heard/<n> and gives replies/<n>, or the last reply there is.
  const ANSWERING: &str = r#"mkdir -p heard
n=$(($(ls heard | wc -l) + 1))
cat > heard/$n
id=$(tail -n 1 heard/$n | sed -n 's/^unlock id: //p')
[ -f replies/$n ] || n=$(ls replies | sort -n | tail -n 1)
sed "s/ID/$id/" replies/$n
"#;

  fn answers(points: &[&str]) -> String {
    let each: Vec<String> = points.iter().map(|point| format!(r#"{{"point": "{}", "checked": "opened a.rs", "found": "nothing on {}"}}"#, point, point)).collect();
    format!(r#""answers": [{}]"#, each.join(", "))
  }

  fn approve(points: &[&str]) -> String {
    format!("{{\"verdict\": \"approve\", \"id\": \"ID\", {}}}\n", answers(points))
  }

  fn finding(problem: &str, lines: &str) -> String {
    format!(r#"{{"rule": "it works", "at": "quoted.txt:1", "lines": "{}", "problem": "{}", "level": "certain", "harm": "high"}}"#, lines, problem)
  }

  fn reject(problem: &str, points: &[&str]) -> String {
    let found = finding(problem, "a quoted line");
    format!("{{\"verdict\": \"reject\", \"id\": \"ID\", \"findings\": [{}], {}}}\n", found, answers(points))
  }

  fn replying(replies: &[String]) -> Project {
    let project = shipping(&[("Review it", POINTS), ("After", NEEDS_OK)]);
    project.write("reviewer.sh", ANSWERING);
    for (index, reply) in replies.iter().enumerate() {
      project.write(&format!("replies/{}", index + 1), reply);
    }
    project
  }

  fn go(project: &Project) -> String {
    project.saga(&["go", "--saga", "ship"]).text
  }

  fn heard(project: &Project, number: usize) -> String {
    fs::read_to_string(project.root.join(format!("heard/{}", number))).unwrap_or_default()
  }

  fn asked(project: &Project) -> usize {
    fs::read_dir(project.root.join("heard")).map_or(0, |briefs| briefs.count())
  }

  fn log(project: &Project) -> String {
    project.saga(&["status", "--saga", "ship", "--agent-output", "--step", "1"]).text
  }

  #[test]
  fn a_complete_first_answer_passes_and_is_asked_nothing_more() {
    let project = replying(&[approve(&["Correctness", "Security", "Tests"])]);

    let run = go(&project);

    has(&run, "  reviewed 1. Review it (approved)\n");
    assert_eq!(asked(&project), 1);
    has(&heard(&project, 1), "\n- Correctness\n- Security\n- Tests\n");
    has(&heard(&project, 1), r#""answers": [{"point": "the point", "checked": "#);
    has(
      &log(&project),
      "\nsaga: answer: \"Correctness\": opened a.rs; nothing on Correctness\nsaga: answer: \"Security\": opened a.rs; nothing on Security\nsaga: answer: \"Tests\": opened a.rs; nothing on Tests\n",
    );
  }

  #[test]
  fn an_approval_without_answers_is_sent_back_and_passes_once_they_are_complete() {
    let project = replying(&[approve(&["Correctness"]), approve(&["Security", "Tests"])]);

    let run = go(&project);

    has(&run, "  reviewed 1. Review it (approved)\n");
    assert_eq!(asked(&project), 2);
    let sent = heard(&project, 2);
    has(&sent, "\n- Security\n- Tests\n\nThe brief again:\n\nReview step 1");
    has(&sent, "\n- Security\n- Tests\n");
    lacks(&sent, "Correctness");
    has(&log(&project), " sent back\n");
    has(&log(&project), "\nsaga: answer: \"Correctness\": opened a.rs; nothing on Correctness\nsaga: answer: \"Security\": ");
  }

  #[test]
  fn five_follow_ups_each_name_what_is_still_missing_and_count_as_one_round() {
    let bare = String::from("{\"verdict\": \"approve\", \"id\": \"ID\"}\n");
    let replies = [bare.clone(), approve(&["Tests"]), String::from("thinking\n"), approve(&["Security"]), bare, approve(&["Correctness"])];
    let project = replying(&replies);
    project.cap(1);

    let run = go(&project);

    has(&run, "  reviewed 1. Review it (approved)\n");
    assert_eq!(asked(&project), 6);
    has(&heard(&project, 2), "\n- Correctness\n- Security\n- Tests\n");
    for number in [3, 4] {
      has(&heard(&project, number), "\n- Correctness\n- Security\n\nThe brief");
    }
    for number in [5, 6] {
      has(&heard(&project, number), "\n- Correctness\n\nThe brief");
    }
  }

  #[test]
  fn a_review_that_never_answers_every_point_goes_to_the_user_and_never_passes() {
    let project = replying(&[approve(&["Correctness"])]);

    let run = go(&project);

    assert_eq!(asked(&project), 6);
    has(&run, "Ship: stopped at step 1 of 2, for the agent\nstop: stuck: no answer to Security, Tests\n");
    has(&run, "\nnext: tell the user why it is stuck, then stop; ");
    lacks(&run, "passed step 1");
    has(&go(&project), "stop: stuck: no answer to Security, Tests\n");
    assert_eq!(asked(&project), 12);
  }

  #[test]
  fn a_rejection_with_missing_points_is_sent_back_and_keeps_its_findings() {
    let project = replying(&[reject("one", &["Correctness"]), approve(&["Security"]), reject("two", &["Tests"])]);

    let run = go(&project);

    has(&run, "finding: 1. high harm, certain: quoted.txt:1: one (rule: it works)\nfinding: 2. high harm, certain: quoted.txt:1: two (rule: it works)\n");
    assert_eq!(asked(&project), 3);
    let log = log(&project);
    has(&log, "\nsaga: kept: high harm, certain: quoted.txt:1: one (rule: it works)\n");
    lacks(&log, "saga: kept: high harm, certain: quoted.txt:1: two");
  }

  #[test]
  fn a_finding_told_twice_counts_once() {
    let project = replying(&[reject("one", &["Correctness"]), reject("one", &["Security", "Tests"])]);

    let run = go(&project);

    has(&run, "finding: 1. high harm, certain: quoted.txt:1: one (rule: it works)\n");
    lacks(&run, "finding: 2.");
  }

  #[test]
  fn a_rejection_that_never_answers_every_point_goes_to_the_user_with_its_findings() {
    let project = replying(&[reject("one", &["Correctness", "Tests"])]);

    let run = go(&project);

    assert_eq!(asked(&project), 6);
    has(&run, "stop: stuck: no answer to Security; found high harm, certain: quoted.txt:1: one (rule: it works)\n");
  }

  #[test]
  fn a_quote_goes_back_before_the_points_do() {
    let unquoted = reject("one", &["Correctness"]).replace("a quoted line", "never there");
    let project = replying(&[unquoted, reject("two", &["Security"]), approve(&["Tests"])]);

    let run = go(&project);

    assert_eq!(asked(&project), 3);
    has(&heard(&project, 2), "\n- high harm, certain: quoted.txt:1: one (rule: it works)\n");
    has(&heard(&project, 3), "\n- Tests\n\nThe brief");
    has(&run, "finding: 1. high harm, certain: quoted.txt:1: two (rule: it works)\n");
    lacks(&run, "finding: 2.");
  }

  #[test]
  fn an_escalation_needs_no_answers() {
    let project = replying(&[String::from("{\"verdict\": \"escalate\", \"id\": \"ID\", \"reason\": \"a matter of taste\"}\n")]);

    let run = go(&project);

    assert_eq!(asked(&project), 1);
    has(&run, "a matter of taste");
  }

  #[test]
  fn an_answer_counts_only_with_both_parts_filled_whatever_its_case() {
    let halves = r#""answers": [{"point": " correctness ", "checked": "opened a.rs", "found": "nothing"}, {"point": "Security", "checked": "opened a.rs"}, {"point": "Tests", "checked": " ", "found": "nothing"}, {"point": "Style", "checked": "a", "found": "b"}]"#;
    let project = replying(&[format!("{{\"verdict\": \"approve\", \"id\": \"ID\", {}}}\n", halves), approve(&["Security", "Tests"])]);

    let run = go(&project);

    has(&run, "  reviewed 1. Review it (approved)\n");
    has(&heard(&project, 2), "\n- Security\n- Tests\n\nThe brief");
    lacks(&log(&project), r#"saga: answer: "Style""#);
  }

  #[test]
  fn a_step_without_points_passes_over_answers() {
    let project = shipping(&[("Review it", REVIEW), ("After", NEEDS_OK)]);
    project.answer(approve(&["Correctness"]).trim());

    has(&go(&project), "  reviewed 1. Review it (approved)\n");

    lacks(&log(&project), "saga: answer: ");
    lacks(&fs::read_to_string(project.root.join("brief.txt")).unwrap(), "answers");
  }

  fn left_alone(replies: &[String], asked_before: usize) -> Project {
    let project = replying(replies);
    let held = ANSWERING.replace("[ -f replies", &format!("if [ $n = {} ]; then touch reviewing; while [ -f slow ]; do sleep 0.05; done; fi\n[ -f replies", asked_before));
    project.write("reviewer.sh", &held);
    project.write("slow", "");
    let mut run = project.spawn(&["go", "--saga", "ship"]);
    assert!(eventually(|| project.root.join("reviewing").exists()));
    run.child.kill().unwrap();
    run.child.wait().unwrap();
    project.remove("slow");
    project
  }

  #[test]
  fn an_incomplete_approval_nobody_watched_never_passes_and_is_reviewed_again() {
    let project = left_alone(&[approve(&["Correctness"]), approve(&["Correctness", "Security", "Tests"])], 1);

    assert!(eventually(|| go(&project).contains("reviewed 1. Review it (approved, 2 rounds)")), "{}", go(&project));

    assert_eq!(asked(&project), 2);
  }

  #[test]
  fn a_follow_up_nobody_watched_completes_the_answers_heard_before_it() {
    let project = left_alone(&[approve(&["Correctness"]), approve(&["Security", "Tests"])], 2);

    let mut run = String::new();
    eventually(|| {
      run = go(&project);
      run.contains("stopped at step 2") || asked(&project) > 2
    });

    has(&run, "stopped at step 2 of 2");
    assert_eq!(asked(&project), 2);
    lacks(&fs::read_to_string(project.root.join(".saga/history/ship.log")).unwrap(), "interrupted");
  }

  #[test]
  fn a_follow_up_nobody_watched_keeps_the_findings_heard_before_it() {
    let project = left_alone(&[reject("one", &["Correctness"]), approve(&["Correctness", "Security", "Tests"])], 2);
    let mut run = String::new();

    let shown = eventually(|| {
      run = go(&project);
      run.contains("finding: ")
    });

    assert!(shown, "{}", run);
    has(&run, "finding: 1. high harm, certain: quoted.txt:1: one (rule: it works)\n");
    assert_eq!(asked(&project), 2);
  }

  #[test]
  fn points_that_say_nothing_are_refused() {
    let project = Project::new();
    for (listed, refusal) in [
      ("[]", "answers in sagas/odd.toml must name at least one point"),
      (r#"["Security", " "]"#, "answers in sagas/odd.toml must hold points of one line each"),
      (r#"["Security\nTests"]"#, "answers in sagas/odd.toml must hold points of one line each"),
      (r#"["Security", "security "]"#, "answers in sagas/odd.toml names security twice"),
    ] {
      project.write("sagas/odd.toml", &saga_of("Odd", &[("Review it", &format!("{{ gate = \"agent_review\", answers = {} }}", listed))]));

      let odd = project.saga(&["start", "odd"]);

      assert_eq!(odd.code, 2, "{}", odd.text);
      has(&odd.text, refusal);
    }
  }

  #[test]
  fn points_changed_while_the_reviewer_works_cancel_its_review() {
    let project = replying(&[approve(&["Correctness", "Security", "Tests"])]);
    project.write("reviewer.sh", &format!("{}while [ -f slow ]; do sleep 0.05; done\n", ANSWERING.replace("sed \"s/ID", "touch reviewing\nsed \"s/ID")));
    project.write("slow", "");
    let running = project.spawn(&["go", "--saga", "ship"]);
    assert!(eventually(|| project.root.join("reviewing").exists()));
    project.write("sagas/ship.toml", &saga_of("Ship", &[("Review it", REVIEW), ("After", NEEDS_OK)]));
    project.remove("slow");

    let run = finished(running);

    has(&run.text, "changed during the review");
  }
}

/// Every word an agent is sent comes from the toml. Each entry here holds words that stand nowhere in the code, so a word that comes out beside them and the facts is saga's own.
mod the_wording {
  use super::*;

  const FILE: &str = "config-home/saga/prompts.toml";

  const MADE_UP: &str = r#"
[reviewer]
brief = """
azure {step} | {saga} | {project} | {prompt} | {"id": "{id}"}

amber {changes}

beige {for_the_user}

coral {points}
under coral

denim {decisions}

unlock id: {id}
"""
for_the_user = "ebony"
no_verdict = "fawn\n\n{brief}"
quote_not_found = "Your reply did not quote ivory {findings}\n\n{brief}"
points_missing = "jade {missing}\n\n{brief}"

[builder]
brief = """
khaki {step} | {saga} | {prompt} | {check}

lilac {chapter}

mauve {failed}

navy {decisions}

ochre {findings}
"""

[agent]
rule = "pearl {go}"
reminder.text = "quartz {saga} {minutes}\n\n{status}"
"#;

  /// The stops, each with two made-up words.
  const STOPS: [&str; 21] = [
    "running",
    "ready",
    "check_failed",
    "review_rejected",
    "fix",
    "fix_failed",
    "user_rejected",
    "when_failed",
    "needs",
    "stuck",
    "asks_the_user",
    "waits_until",
    "paused",
    "stopped_by_the_user",
    "complete",
    "ended",
    "refused",
    "lint",
    "not_started",
    "set_up",
    "owned_elsewhere",
  ];

  /// The advice after what saga found, each with a made-up word.
  const ADVICE: &str = r#"
[agent.user_rejected]
no_reason = "almond"

[agent.lint]
file_exists = "birch {path}"
file_sections = "cedar {path}"
freshness = "dune {path}"
line_count = "elm"
uncommitted = "fern {question}"
"#;

  const WEAK: [(&str, &str); 6] = [
    ("Exists", r#"{ gate = "file_exists", path = "a.md" }"#),
    ("Sections", r##"{ gate = "file_sections", path = "b.md", sections = ["# One"] }"##),
    ("Fresh", r#"{ gate = "command_succeed", run = "test c.md -nt d.md" }"#),
    ("Count", r#"{ gate = "command_succeed", run = "ls | wc -l" }"#),
    ("Show it", USER),
    ("Commit", r#"{ gate = "command_succeed", run = "git status --porcelain" }"#),
  ];

  const FOUND: [&str; 5] = [
    "warning: step 1: an empty file at a.md passes",
    "warning: step 2: headings alone in b.md pass",
    "warning: step 3: touching c.md passes",
    "warning: step 4: a count of lines passes on files with nothing in them",
    "warning: step 7: it goes on while step 5 waits for the user, before the commit at step 6",
  ];

  fn weak() -> Project {
    let project = Project::new();
    let saga = saga_of("Weak", &WEAK);
    project.write(".saga/sagas/weak.toml", &format!("{saga}\n[[step]]\nid = \"after\"\nlabel = \"After\"\nneeds = []\nprompt = \"After\"\ncheck = {NEEDS_OK}\n"));
    project
  }

  fn warned(run: &Run) -> Vec<String> {
    run.text.lines().filter(|line| line.starts_with("warning: ")).map(String::from).collect()
  }

  #[test]
  fn what_lint_advises_is_the_file_s_and_what_it_found_is_saga_s() {
    let project = weak();
    project.write(FILE, ADVICE);

    let runs = [project.saga(&["lint", "weak"]), project.saga(&["status", "--preview", "weak"])];

    let advice = ["birch a.md", "cedar b.md", "dune c.md", "elm", "fern 5"];
    let expected: Vec<String> = FOUND.iter().zip(advice).map(|(found, advice)| format!("{found}; {advice}")).collect();
    assert_eq!(runs.each_ref().map(warned), [expected.clone(), expected]);
    assert_eq!(runs.map(|run| run.code), [1, 0]);
  }

  #[test]
  fn advice_that_is_empty_is_left_out_and_advice_that_is_missing_is_named() {
    let project = weak();
    project.write(FILE, "[agent.lint]\nfile_exists = \"\"\nfile_sections = \"one\\ntwo\\n\"\n");

    let run = project.saga(&["lint", "weak"]);

    let lines = warned(&run);
    assert_eq!(lines[..2], [String::from(FOUND[0]), format!("{}; one two", FOUND[1])]);
    for (line, (found, entry)) in lines[2..].iter().zip(FOUND[2..].iter().zip(["freshness", "line_count", "uncommitted"])) {
      assert!(line.starts_with(&format!("{found}; /")) && line.ends_with(&format!("prompts.toml has no agent.lint.{entry}")), "{}", line);
    }
    assert_eq!((lines.len(), run.code), (5, 1), "{}", run.text);
  }

  #[test]
  fn a_reject_without_a_reason_gives_the_agent_the_words_of_the_file() {
    for (file, end) in [(ADVICE, "; almond\n"), ("[agent.user_rejected]\nno_reason = \"\"\n", "\n")] {
      let project = shipping(&[("Show it", USER)]);
      project.saga(&["go"]);
      let id = project.id("ship");
      project.write(FILE, file);

      let reject = project.saga(&["reject", "--id", &id, "--no-reason"]);

      assert_eq!(reject.code, 0, "{}", reject.text);
      has(&reject.text, &format!("rejected step 1: the user gave no reason{end}"));
      has(&project.status("ship"), &format!("finding: 1. the user gave no reason{end}"));
    }
  }

  #[test]
  fn a_reject_counts_when_the_file_has_no_words_for_it() {
    for (file, missing) in [(Some(""), "prompts.toml has no agent.user_rejected.no_reason\n"), (None, "prompts.toml: run saga init, which writes it\n")] {
      let project = shipping(&[("Show it", USER)]);
      project.saga(&["go"]);
      let id = project.id("ship");
      match file {
        Some(text) => project.write(FILE, text),
        None => fs::remove_file(project.root.join(FILE)).unwrap(),
      }

      let reject = project.saga(&["reject", "--id", &id, "--no-reason"]);

      assert_eq!((reject.code, project.state("ship").as_str()), (0, "agent"), "{}", reject.text);
      let line = reject.text.lines().find(|line| line.starts_with("rejected step 1: ")).unwrap();
      assert!(line.starts_with("rejected step 1: the user gave no reason; ") && format!("{line}\n").ends_with(missing), "{}", line);
      let status = project.status("ship");
      let finding = status.lines().find(|line| line.starts_with("finding: 1. ")).unwrap();
      assert_eq!(finding.strip_prefix("finding: 1. "), line.strip_prefix("rejected step 1: "));
    }
  }

  #[test]
  fn no_reason_answers_only_the_question_it_names() {
    let project = shipping(&[("Show it", USER)]);
    project.saga(&["go"]);
    let first = project.id("ship");
    project.saga(&["reject", "--id", &first, "too soon"]);
    project.saga(&["go"]);
    let second = project.id("ship");

    let stale = project.saga(&["reject", "--id", &first, "--no-reason"]);
    let unnamed = [&["reject", "--no-reason"][..], &["reject", "--id", "--no-reason"]].map(|words| project.saga(words));

    assert_ne!(first, second);
    has(&stale.text, &format!("request {first} is stale: the window shows the current one\n"));
    assert_eq!((stale.code, unnamed.each_ref().map(|run| run.code)), (2, [2; 2]), "{}{}", unnamed[0].text, unnamed[1].text);
    assert_eq!((project.id("ship"), project.state("ship")), (second, String::from("user")));
  }

  fn made_up() -> String {
    let stops = STOPS.map(|stop| format!("[agent.{stop}]\nhint = \"violet {stop}\"\nnext = \"walnut {stop}\"\n"));
    format!("{}\n{}", MADE_UP, stops.join("\n"))
  }

  /// A review step whose every hook run keeps what it read, with the made-up words in place.
  fn hearing(check: &str, prompt: &str) -> Project {
    let project = Project::new();
    project.write(FILE, &made_up());
    project.write(
      "reviewer.sh",
      "n=$(($(cat runs 2>/dev/null || echo 0) + 1)); echo $n > runs; cat > sent-$n\nid=$(tail -n 1 sent-$n | sed -n 's/^unlock id: //p')\nif [ -f reply-$n ]; then sed \"s/ID/$id/\" reply-$n; else sed \"s/ID/$id/\" reply; fi\n",
    );
    project.write("reply", "{\"verdict\": \"approve\", \"id\": \"ID\"}\n");
    project.write(
      "sagas/ship.toml",
      &format!("version = 1\nname = \"Ship\"\n\n[[step]]\nlabel = \"Harbor\"\nprompt = \"\"\"{}\"\"\"\ncheck = {}\n", prompt, check),
    );
    project.write(".saga/repos", "");
    let start = project.saga(&["start", "ship"]);
    assert_eq!(start.code, 0, "{}", start.text);
    project
  }

  fn sent(project: &Project, number: usize) -> String {
    fs::read_to_string(project.root.join(format!("sent-{}", number))).unwrap()
  }

  fn id_in(text: &str) -> String {
    String::from(text.lines().last().and_then(|line| line.strip_prefix("unlock id: ")).unwrap_or_else(|| panic!("no id in {}", text)))
  }

  fn folder(project: &Project) -> String {
    fs::canonicalize(&project.root).unwrap().display().to_string()
  }

  #[test]
  fn a_review_and_each_of_its_follow_ups_are_the_toml_s_text_byte_for_byte() {
    let project = hearing(r#"{ gate = "agent_review", answers = ["Hull", "Mast"] }"#, "Look {id}\n\n{points} and {nothing}");
    project.write(".saga/decisions.md", "one {prompt}\n\ntwo\n");
    project.write("reply-1", "no answer at all\n");
    let finding = r#"{"rule": "r", "at": "quoted.txt:1", "lines": "never there", "problem": "p", "level": "certain", "harm": "low"}"#;
    project.write("reply-2", &format!("{{\"verdict\": \"reject\", \"id\": \"ID\", \"findings\": [{}]}}\n", finding));
    let answer = |point: &str| format!("{{\"verdict\": \"approve\", \"id\": \"ID\", \"answers\": [{{\"point\": \"{}\", \"checked\": \"c\", \"found\": \"f\"}}]}}\n", point);
    project.write("reply-3", &answer("Hull"));
    project.write("reply-4", &answer("Mast"));

    let go = project.saga(&["go"]);

    assert_eq!(go.code, 0, "{}", go.text);
    let id = id_in(&sent(&project, 1));
    let brief = |points: &str| {
      let first = format!("azure 1 | Ship | {} | Look {{id}}\n\n{{points}} and {{nothing}} | {{\"id\": \"{}\"}}", folder(&project), id);
      format!("{}\n\namber the working tree\n\ncoral {}\nunder coral\n\ndenim one {{prompt}}\n\ntwo\n\nunlock id: {}\n", first, points, id)
    };
    let both = brief("- Hull\n- Mast");
    assert_eq!(sent(&project, 1), both);
    assert_eq!(sent(&project, 2), format!("fawn\n\n{}", both));
    assert_eq!(sent(&project, 3), format!("Your reply did not quote ivory - low harm, certain: quoted.txt:1: p (rule: r)\n\n{}", both));
    assert_eq!(sent(&project, 4), format!("jade - Mast\n\n{}", brief("- Mast")));
  }

  #[test]
  fn a_review_for_the_user_holds_that_paragraph_and_leaves_out_the_empty_ones() {
    let project = Project::new();
    project.write("config-home/saga/config.toml", "[saga]\napprove_for_me = true\n");
    project.write(FILE, &made_up());
    project.write("reviewer.sh", "cat > sent-1\nprintf '{\"verdict\": \"approve\", \"id\": \"%s\"}\\n' \"$(tail -n 1 sent-1 | cut -c 12-)\"\n");
    project.start("ship", &saga_of("Ship", &[("Show it", USER)]));
    let repository = Command::new("git").args(["init", "-q"]).current_dir(&project.root).status().unwrap();
    assert!(repository.success());

    let go = project.saga(&["go"]);

    assert_eq!(go.code, 0, "{}", go.text);
    let text = sent(&project, 1);
    let id = id_in(&text);
    let changes = format!(".saga/review/ship/1-{}.diff", project.root.file_name().unwrap().to_string_lossy());
    assert_eq!(
      text,
      format!("azure 1 | Ship | {} | Show it | {{\"id\": \"{}\"}}\n\namber {}\n\nbeige ebony\n\nunlock id: {}\n", folder(&project), id, changes, id)
    );
  }

  #[test]
  fn a_build_is_the_toml_s_text_byte_for_byte_before_and_after_a_failure() {
    let project = hearing(r#"{ gate = "agent_build", run = "echo torn; echo; echo again; test -f ok" }"#, "Mend {step}\n\nall of it");
    project.write("builder.sh", "n=$(($(cat runs 2>/dev/null || echo 0) + 1)); echo $n > runs; cat > sent-$n\n");

    let failed = project.saga(&["go"]);
    project.write(".saga/decisions.md", "blue sails\n");
    let shown = project.saga(&["status", "--brief"]);
    project.saga(&["go"]);

    assert_eq!(shown.text, sent(&project, 2));
    let check = "command `echo torn; echo; echo again; test -f ok` must pass";
    let first = format!("khaki 1 | Ship | Mend {{step}}\n\nall of it | {}\n\nlilac Harbor", check);
    assert_eq!(sent(&project, 1), format!("{}\n", first), "{}", failed.text);
    assert_eq!(sent(&project, 2), format!("{}\n\nmauve exit status: 1, expected 0\ntorn\n\nagain\n\nnavy blue sails\n", first));
  }

  #[test]
  fn a_reminder_is_the_toml_s_text_with_the_saga_s_status_in_it() {
    let project = shipping(&[("Build", NEEDS_OK)]);
    project.write(FILE, &made_up());
    project.write(".saga/config.toml", "[saga]\nhooks.remind = \"cat > reminder\"\n");
    let path = ".saga/state/ship.toml";
    let text = fs::read_to_string(project.root.join(path)).unwrap();
    let run = text.lines().find(|line| line.starts_with("run = ")).unwrap();
    let hours_ago = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap() - Duration::from_secs(90 * 60 + 5);
    project.write(path, &text.replace(run, &format!("run = {}", hours_ago.as_nanos())));
    let _ = fs::remove_file(project.root.join(".saga/history/ship.log"));

    let run = project.saga(&["remind"]);

    assert_eq!((run.code, run.text.as_str()), (0, "reminded: ship\n"));
    let status = project.status("ship");
    assert_eq!(fs::read_to_string(project.root.join("reminder")).unwrap(), format!("quartz Ship 90\n\n{}", status));
  }

  /// All a command prints: the facts as they stand here, then the toml's three lines and nothing else.
  fn says(run: &Run, stop: &str, facts: &str) {
    assert_eq!(run.text, format!("{facts}\nhint: violet {stop}\nrule: pearl saga go\nnext: walnut {stop}\n"));
  }

  /// A stop's facts: its first line, what stopped it and the step.
  fn at(place: &str, stop: &str, step: &str, more: &str) -> String {
    format!("Ship: {place}\nstop: {stop}\nprompt: {step}\n{more}")
  }

  #[test]
  fn every_stop_says_the_toml_s_lines_and_nothing_else() {
    let fixes = "version = 1\nname = \"Fixes\"\n\n[[step]]\nprompt = \"Prove it\"\ncheck = { gate = \"command_succeed\", run = \"test -f fixed\" }\n";
    let project = |steps: &str| {
      let project = Project::new();
      project.write(FILE, &made_up());
      project.write("chapters/prove.toml", fixes);
      project.write("sagas/ship.toml", &format!("version = 1\nname = \"Ship\"\n{}", steps));
      project
    };
    let step = |more: &str| format!("\n[[step]]\nprompt = \"Do it\"\n{}\n", more);
    let command = step(&format!("check = {}", NEEDS_OK));

    let failing = project(&command);
    says(&failing.saga(&["status", "--preview", "ship"]), "not_started", "Ship\n  locked  1. Do it\n");
    says(&failing.saga(&["lint", "ship"]), "lint", "");
    let root = failing.root.display();
    let files = format!("state: {root}/.saga/state/ship.toml\nwindow: saga window {root}\nconfig: {root}/config-home/saga/config.toml\nconfig: {root}/.saga/config.toml\n");
    let ready = format!("Ship: running step 1 of 1\n{files}prompt: Do it\ncheck: command `test -f ok` must pass\n");
    says(&failing.saga(&["start", "ship"]), "ready", &ready);
    says(
      &failing.saga(&["go"]),
      "check_failed",
      &at("stopped at step 1 of 1, for the agent", "check failed: exit status: 1, expected 0", "Do it", "check: command `test -f ok` must pass\n"),
    );
    says(&failing.saga(&["stop"]), "paused", "Ship: paused at step 1 of 1\n");
    says(&failing.saga(&["stop", "--hold"]), "stopped_by_the_user", "Ship: stopped by the user at step 1 of 1\n");
    failing.write("ok", "");
    failing.saga(&["resume"]);
    says(&failing.saga(&["go"]), "complete", "passed step 1\nShip: complete\nsince your last answer:\n  passed 1. Do it\n");
    says(&failing.saga(&["end", "--reason", "done", "ship"]), "ended", "ended ship\n");
    let nowhere = format!("saga: no saga nowhere: looked in {root}/sagas, {root}/config-home/saga/sagas\n");
    says(&failing.saga(&["start", "nowhere"]), "refused", &nowhere);

    let finding = "finding: 1. high harm, certain: quoted.txt:1: wrong (rule: it works)\n";
    let rejected = project(&step("check = { gate = \"agent_review\" }"));
    rejected.saga(&["start", "ship"]);
    rejected.rejects(&["wrong"]);
    says(
      &rejected.saga(&["go"]),
      "review_rejected",
      &at("stopped at step 1 of 1, round 2, for the agent", "review rejected", "Do it", &format!("check: the reviewer approves\n{finding}")),
    );
    rejected.escalates("ask");
    says(&rejected.saga(&["go"]), "stuck", &at("stopped at step 1 of 1, round 2, for the agent", "stuck: ask", "Do it", "check: the reviewer approves\n"));

    let fixing = project(&step("check = { gate = \"agent_review\" }\non_dirty = \"prove\""));
    fixing.saga(&["start", "ship"]);
    fixing.rejects(&["wrong"]);
    let fix = "stopped at step 1 of 1, fix 1 of 1, round 2, for the agent";
    let proof = format!("check: command `test -f fixed` must pass\n{finding}");
    says(&fixing.saga(&["go"]), "fix", &at(fix, "review rejected", "Prove it", &proof));
    says(&fixing.saga(&["go"]), "fix_failed", &at(fix, "check failed: exit status: 1, expected 0", "Prove it", &proof));

    let asked = project(&step(&format!("check = {}", USER)));
    asked.saga(&["start", "ship"]);
    let go = asked.saga(&["go"]);
    let sign_off = format!("sign-off: Do it\nid: {}", asked.id("ship"));
    says(&go, "asks_the_user", &at("stopped at step 1 of 1, for the user", &sign_off, "Do it", "check: the user signs off\n"));
    asked.saga(&["reject", "no"]);
    says(
      &asked.saga(&["status"]),
      "user_rejected",
      &at("stopped at step 1 of 1, round 2, for the agent", "rejected by the user", "Do it", "check: the user signs off\nfinding: 1. no\n"),
    );

    let timed = project(&step(&format!("not_before = \"2099-01-01 00:00\"\ncheck = {}", PASS)));
    timed.saga(&["start", "ship"]);
    says(
      &timed.saga(&["go"]),
      "waits_until",
      &at("waiting at step 1 of 1", "waits until 2099-01-01 00:00", "Do it", "check: command `exit 0` must pass\n"),
    );

    let when = project(&step(&format!("when = \"sh -c 'exit 7'\"\ncheck = {}", PASS)));
    when.saga(&["start", "ship"]);
    says(
      &when.saga(&["go"]),
      "when_failed",
      &at(
        "stopped at step 1 of 1, for the agent",
        "when failed: `sh -c 'exit 7'` exited with exit status: 7, expected 0",
        "Do it",
        "check: command `exit 0` must pass\n",
      ),
    );
  }

  #[test]
  fn a_running_gate_a_need_and_a_saga_of_another_session_say_the_toml_s_lines() {
    let project = Project::new();
    project.write(FILE, &made_up());
    project.start("ship", &saga_of("Ship", &[("Wait", &format!("{{ gate = \"command_succeed\", run = \"{}\" }}", WAITS))]));
    let going = project.spawn(&["go"]);
    assert!(eventually(|| project.root.join("asking").exists()));
    let check = format!("prompt: Wait\ncheck: command `{WAITS}` must pass\n");
    says(&project.saga(&["status"]), "running", &format!("Ship: running step 1 of 1\nrunning: check\n{check}"));
    project.write("ok", "");
    finished(going);

    let owned = Project::new();
    owned.write(FILE, &made_up());
    owned.start("ship", &saga_of("Ship", &[("Wait", NEEDS_OK)]));
    owned.saga(&["go", "--saga", "ship", "--session", "first"]);
    assert_eq!(owned.saga(&["status", "--session", "second"]).text, "owned by first: ship\n\nnext: walnut owned_elsewhere\n");
  }

  #[test]
  fn without_the_file_no_agent_starts_nothing_is_counted_and_nobody_is_asked() {
    for (check, hook) in [(REVIEW, "reviews.txt"), (USER, "reviews.txt"), (r#"{ gate = "agent_build", run = "true" }"#, "builds.txt")] {
      let project = Project::new();
      project.write("config-home/saga/config.toml", "[saga]\napprove_for_me = true\n");
      project.start("ship", &saga_of("Ship", &[("Do it", check)]));
      let before = fs::read_to_string(project.root.join(".saga/state/ship.toml")).unwrap();
      project.remove(FILE);

      for _ in 0..7 {
        let go = project.saga(&["go"]);
        assert_eq!(go.code, 2, "{}", go.text);
        has(&go.text, "/config-home/saga/prompts.toml: run saga init, which writes it\n");
      }

      assert!(!project.root.join(hook).exists());
      assert_eq!(fs::read_to_string(project.root.join(".saga/state/ship.toml")).unwrap(), before);
      assert_eq!(project.requests(), 0);
      project.write(FILE, PROMPTS);
      let go = project.saga(&["go"]);
      assert_eq!(go.code, 0, "{}", go.text);
      assert_eq!(project.lines(hook), 1);
    }
  }

  #[test]
  fn a_missing_entry_is_named_and_a_check_still_runs() {
    let project = shipping(&[("Build", PASS), ("Review", REVIEW)]);
    project.write(FILE, "[agent]\nrule = \"r\"\n");

    let go = project.saga(&["go"]);

    assert_eq!(go.code, 2, "{}", go.text);
    has(&go.text, "passed step 1\n");
    has(&go.text, "/config-home/saga/prompts.toml has no reviewer.brief\n");
    let status = project.status("ship");
    has(&status, "\nhint: ");
    has(&status, "/config-home/saga/prompts.toml has no agent.ready.hint\n");
    lacks(&status, "\nnext: ");

    project.remove(FILE);
    fs::create_dir(project.root.join(FILE)).unwrap();
    let go = project.saga(&["go"]);
    assert_eq!(go.code, 2, "{}", go.text);
    has(&go.text, "saga: cannot read ");
    has(&go.text, "/config-home/saga/prompts.toml: ");
  }

  #[test]
  fn a_file_saga_cannot_use_says_which_entry_is_wrong() {
    let id = "[reviewer]\nbrief = \"b\"\nfor_the_user = \"f\"\nno_verdict = \"n\"\nquote_not_found = \"q\"\npoints_missing = \"p\"\n";
    let cases = [
      ("[reviewer]\nbreif = \"b {id}\"\n", "prompts.toml: reviewer.breif is not an entry saga knows"),
      ("[agent.gone]\nhint = \"b\"\n", "prompts.toml: agent.gone.hint is not an entry saga knows"),
      (
        "[reviewer]\nbrief = \"{id} {idea}\"\n",
        "prompts.toml: reviewer.brief uses {idea}, and takes step, saga, project, prompt, changes, for_the_user, points, decisions, last_findings, id",
      ),
      ("[reviewer]\nfor_the_user = \"{id}\"\n", "prompts.toml: reviewer.for_the_user uses {id}, and takes nothing"),
      ("[reviewer]\nbrief = 3\n", "prompts.toml: reviewer.brief is not a text"),
      ("[reviewer\n", "prompts.toml: "),
      (id, "prompts.toml: reviewer.brief has no {id}, so saga could not read the reviewer's answer"),
    ];
    for (text, wanted) in cases {
      let project = shipping(&[("Review", REVIEW)]);
      project.write(FILE, text);

      let go = project.saga(&["go"]);

      assert_eq!(go.code, 2, "{}", go.text);
      has(&go.text, wanted);
      assert_eq!(project.lines("reviews.txt"), 0);
    }
  }

  /// The made-up words, with a review's brief of one paragraph.
  fn compact(brief: &str) -> String {
    let file = made_up();
    let (before, rest) = file.split_once("brief = ").unwrap();
    let after = rest.split_once("for_the_user = ").unwrap().1;
    format!("{before}brief = \"{brief}\"\nfor_the_user = {after}")
  }

  /// A reviewer that finds its id at the end of a brief of one line.
  const COMPACT_REVIEWER: &str = "cat > brief.txt\nprintf '{\"verdict\": \"approve\", \"id\": \"%s\"}\\n' \"$(sed 's/.*ID //' brief.txt)\"\n";

  #[test]
  fn an_id_keeps_its_paragraph_where_there_are_no_decisions() {
    let project = shipping(&[("Review", REVIEW)]);
    project.write("reviewer.sh", COMPACT_REVIEWER);
    project.write(FILE, &compact("{prompt}; decisions: {decisions}; ID {id}"));

    let go = project.saga(&["go"]);

    assert_eq!(go.code, 0, "{}", go.text);
    has(&fs::read_to_string(project.root.join("brief.txt")).unwrap(), "Review; decisions: ; ID ");
  }

  #[test]
  fn an_id_keeps_its_paragraph_in_a_saga_without_a_name() {
    let project = Project::new();
    project.start("ship", &saga_of("", &[("Review", REVIEW)]));
    project.write("reviewer.sh", COMPACT_REVIEWER);
    project.write(FILE, &compact("Review {saga}: {prompt}. ID {id}"));

    let go = project.saga(&["go"]);

    assert_eq!(go.code, 0, "{}", go.text);
    has(&fs::read_to_string(project.root.join("brief.txt")).unwrap(), "Review : Review. ID ");
  }

  #[test]
  fn blank_lines_at_the_end_reach_the_hook_too() {
    let project = shipping(&[("Build", r#"{ gate = "agent_build", run = "true" }"#)]);
    let brief = "[builder]\nbrief = \"First\\n\\n\\n\"\n[agent]\n";
    let file = made_up();
    let (before, rest) = file.split_once("[builder]\n").unwrap();
    project.write(FILE, &format!("{before}{brief}{}", rest.split_once("[agent]\n").unwrap().1));

    let shown = project.saga(&["status", "--brief"]);
    project.saga(&["go"]);

    assert_eq!(shown.text, "First\n\n\n");
    assert_eq!(fs::read_to_string(project.root.join("build-brief.txt")).unwrap(), "First\n\n\n");
  }

  #[test]
  fn blank_lines_reach_the_hook_as_the_toml_has_them() {
    let project = shipping(&[("Build", r#"{ gate = "agent_build", run = "true" }"#)]);
    let brief = "brief = \"\"\"\n\n  First {prompt}  \n\n\nnone {failed}\n\n\n\nSecond\n \n\nnone {decisions}\n\n\"\"\"\n";
    let file = made_up();
    let (before, rest) = file.split_once("[builder]\n").unwrap();
    let after = rest.split_once("[agent]\n").unwrap().1;
    project.write(FILE, &format!("{before}[builder]\n{brief}[agent]\n{after}"));

    let go = project.saga(&["go"]);

    assert_eq!(go.code, 0, "{}", go.text);
    assert_eq!(fs::read_to_string(project.root.join("build-brief.txt")).unwrap(), "\n  First Build  \n\n\nSecond\n");
  }

  #[test]
  fn a_step_or_its_chapter_replaces_the_whole_brief() {
    let project = Project::new();
    project.write("builder.sh", "cat > built\n");
    let step = |more: &str| format!("\n[[step]]\nprompt = \"Do it\"\n{}\n", more);
    let own = step(&format!("reviewer_brief = \"own {{prompt}} {{id}}\\nunlock id: {{id}}\"\ncheck = {}", REVIEW));
    let of_the_file = step("check = { gate = \"agent_build\", run = \"true\" }");
    project.start("ship", &format!("version = 1\nname = \"Ship\"\nbuilder_brief = \"for all: {{prompt}}\"\n{}{}", own, of_the_file));

    let go = project.saga(&["go"]);

    assert_eq!(go.code, 0, "{}", go.text);
    let brief = fs::read_to_string(project.root.join("brief.txt")).unwrap();
    let id = id_in(&brief);
    assert_eq!(brief, format!("own Do it {}\nunlock id: {}\n", id, id));
    assert_eq!(fs::read_to_string(project.root.join("built")).unwrap(), "for all: Do it\n");
  }

  #[test]
  fn a_brief_a_step_cannot_use_is_refused_before_it_starts() {
    let cases = [
      (format!("reviewer_brief = \"b {{id}}\"\ncheck = {}", PASS), "step 1 of sagas/ship.toml holds reviewer_brief, which only a reviewed step takes"),
      (format!("builder_brief = \"b\"\ncheck = {}", REVIEW), "step 1 of sagas/ship.toml holds builder_brief, which only an agent_build step takes"),
      (
        format!("reviewer_brief = \"b\"\ncheck = {}", REVIEW),
        "reviewer_brief in sagas/ship.toml has no {id}, so saga could not read the reviewer's answer",
      ),
      (
        String::from("builder_brief = \"{id}\"\ncheck = { gate = \"agent_build\", run = \"true\" }"),
        "builder_brief in sagas/ship.toml uses {id}, and takes step, saga, prompt, chapter, check, failed, decisions, findings",
      ),
    ];
    for (step, wanted) in cases {
      let project = Project::new();
      project.write("sagas/ship.toml", &format!("version = 1\nname = \"Ship\"\n\n[[step]]\nprompt = \"Do it\"\n{}\n", step));

      let start = project.saga(&["start", "ship"]);

      assert_eq!(start.code, 2, "{}", start.text);
      has(&start.text, wanted);
    }
  }

  #[test]
  fn init_writes_the_file_once_and_never_changes_it() {
    let project = Project::new();
    project.remove(FILE);

    let first = project.saga(&["init"]);
    let written = fs::read_to_string(project.root.join(FILE)).unwrap();
    project.write(FILE, &made_up());
    let second = project.saga(&["init"]);

    has(&first.text, "/config-home/saga/prompts.toml\n");
    assert_eq!(written, PROMPTS);
    lacks(&second.text, "prompts.toml");
    assert_eq!(fs::read_to_string(project.root.join(FILE)).unwrap(), made_up());
    assert!(second.text.ends_with("\n\nhint: violet set_up\nrule: pearl saga go\nnext: walnut set_up\n"), "{}", second.text);
  }

  #[test]
  fn status_brief_prints_what_the_step_then_sends() {
    let project = shipping(&[("Check", PASS), ("Review", REVIEW), ("Build", r#"{ gate = "agent_build", run = "true" }"#)]);
    project.write(".saga/decisions.md", "blue sails\n");

    let nothing = project.saga(&["status", "--brief"]);
    project.write("answer", "no verdict\n");
    project.write("reviewer.sh", "cat > brief.txt; echo ok\n");
    project.saga(&["go"]);
    let shown = project.saga(&["status", "--brief"]);
    project.remove("answer");
    project.write("reviewer.sh", REVIEWER);
    project.saga(&["go"]);

    assert_eq!((nothing.code, nothing.text.as_str()), (0, "step 1 of ship sends nothing: command `exit 0` must pass\n"));
    let brief = fs::read_to_string(project.root.join("brief.txt")).unwrap();
    assert_eq!(shown.text, brief.replace(&id_in(&brief), "<id>"));

    let building = shipping(&[("Build", r#"{ gate = "agent_build", run = "true" }"#)]);
    let shown = building.saga(&["status", "--brief"]);
    building.saga(&["go"]);
    assert_eq!(shown.text, fs::read_to_string(building.root.join("build-brief.txt")).unwrap());
  }
}

mod rules {
  use super::*;

  const RULES: &str = include_str!("../../../library/rules.toml");
  const GLOBAL: &str = "config-home/saga/config.toml";
  const FAILS: &str = r#"{ gate = "command_succeed", run = "touch ran; exit 1" }"#;
  const HOUR: u64 = 60 * 60 * 1000;

  // Answers with the file `answer`, whatever it is asked, and keeps each brief it was given.
  const ANSWERS: &str = r#"brief=$(cat)
echo run >> heard.txt
printf '%s\n' "$brief" > "brief-$(wc -l < heard.txt | tr -d ' ').txt"
id=$(printf '%s\n' "$brief" | sed -n 's/^unlock id: //p' | tail -n 1)
sed "s/ID/$id/" answer
"#;

  // What saga did before these values stood in a file.
  const TODAY: &str = r#"[saga]
round_cap = 10
remind_after = 60
features = { builder = true }

[saga.rules]
check_limit = "30m"
review_limit = "1h"
build_limit = "1h"
hook_limit = "30s"
after_hook_limit = "10m"
wait_limit = "12h"
idle_after = "15m"
idle_after_waking = "2h"
shown_lines = 40
asks_for_verdict = 1
asks_for_quotes = 1
asks_for_points = 5
doubtful_findings = "drop"
unproven_findings = "drop"
low_harm_findings = "send"
empty_rejection = "pass"
"#;

  fn first() -> toml::Table {
    toml::from_str(TODAY).unwrap()
  }

  fn names() -> Vec<String> {
    first()["saga"]["rules"].as_table().unwrap().keys().cloned().collect()
  }

  fn write(project: &Project, change: impl FnOnce(&mut toml::Table)) {
    let mut config = first();
    change(config["saga"]["rules"].as_table_mut().unwrap());
    project.write(GLOBAL, &toml::to_string(&config).unwrap());
  }

  fn set<const N: usize>(project: &Project, rules: [(&str, toml::Value); N]) {
    write(project, |table| table.extend(rules.map(|(rule, value)| (String::from(rule), value))));
  }

  fn with<const N: usize>(steps: &[(&str, &str)], rules: [(&str, toml::Value); N]) -> Project {
    let project = Project::new();
    set(&project, rules);
    project.start("ship", &saga_of("Ship", steps));
    project
  }

  fn finding(problem: &str, lines: &str, level: &str, harm: &str) -> String {
    format!(r#"{{"rule": "it works", "at": "quoted.txt:1", "lines": "{lines}", "problem": "{problem}", "level": "{level}", "harm": "{harm}"}}"#)
  }

  fn rejecting(findings: &[String]) -> String {
    format!(r#"{{"verdict": "reject", "id": "ID", "findings": [{}]}}"#, findings.join(", "))
  }

  fn go(project: &Project) -> Run {
    finished(project.spawn(&["go"]))
  }

  fn history(project: &Project) -> String {
    fs::read_to_string(project.root.join(".saga/history/ship.log")).unwrap_or_default()
  }

  #[test]
  fn a_check_a_reviewer_and_a_builder_are_stopped_at_the_limit_of_each() {
    let waits = format!(r#"{{ gate = "command_succeed", run = "{}" }}"#, WAITS);
    let build = r#"{ gate = "agent_build", run = "exit 0" }"#;
    let cases = [
      ("check_limit", waits.as_str(), "stop: check failed: check timed out"),
      ("review_limit", REVIEW, "review timed out"),
      ("build_limit", build, "stop: build failed: builder timed out"),
    ];
    for (rule, check, said) in cases {
      let project = with(&[("First", check)], [(rule, "1s".into())]);
      project.write("slow", "");
      project.write("builder.sh", "cat > build-brief.txt\nwhile [ -f slow ]; do sleep 0.05; done\n");

      let run = go(&project);

      has(&run.text, said);
    }
  }

  // Makes the saga look as if nothing moved for two hours, so a reminder is due.
  fn still(project: &Project) {
    let path = ".saga/state/ship.toml";
    let text = fs::read_to_string(project.root.join(path)).unwrap();
    let run = text.lines().find(|line| line.starts_with("run = ")).unwrap();
    let hours_ago = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap() - Duration::from_secs(2 * 60 * 60);
    project.write(path, &text.replace(run, &format!("run = {}", hours_ago.as_nanos())));
    let _ = fs::remove_file(project.root.join(".saga/history/ship.log"));
  }

  #[test]
  fn each_hook_is_stopped_at_its_own_limit() {
    let build = r#"{ gate = "agent_build", run = "exit 0" }"#;
    let cases = [
      ("hook_limit", "after_hook_limit", "issues", REVIEW, "issues"),
      ("hook_limit", "after_hook_limit", "remind", REVIEW, "remind"),
      ("after_hook_limit", "hook_limit", "after_read", REVIEW, "go"),
      ("after_hook_limit", "hook_limit", "after_write", build, "go"),
    ];
    for (own, other, hook, check, command) in cases {
      let project = with(&[("First", check)], [(own, "1s".into()), (other, "1h".into())]);
      let slow = "while [ -f reviewer.sh ]; do sleep 0.05; done";
      project.write(".saga/config.toml", &format!("[saga.hooks]\nread = \"sh reviewer.sh\"\nwrite = \"sh builder.sh\"\n{hook} = \"{slow}\"\n"));
      if hook == "remind" {
        still(&project);
      }

      let run = finished(project.spawn(&[command]));

      let stopped = || {
        let said = format!("{}{}", run.text, history(&project));
        said.lines().any(|line| line.contains(&format!("saga.hooks.{hook} ")) && line.ends_with("timed out"))
      };
      assert!(eventually(stopped), "{}: {}{}", hook, run.text, history(&project));
    }
  }

  #[test]
  fn a_session_waits_for_the_user_until_its_limit_and_the_answer_still_counts() {
    let project = with(&[("Show it", USER)], [("wait_limit", "3s".into())]);
    let begun = std::time::Instant::now();

    let mut driver = project.spawn(&["go", "--session", "s1"]);
    assert!(eventually(|| driver.stdout.text().starts_with("waiting for the user\n")), "{}", driver.stderr.text());
    std::thread::sleep(Duration::from_secs(2).saturating_sub(begun.elapsed()));
    let waits = driver.child.try_wait().unwrap().is_none();
    let driver = finished(driver);
    let took = begun.elapsed();
    project.saga(&["accept"]);
    let status = project.saga(&["status"]);

    assert!(waits && took >= Duration::from_secs(3), "{:?}", took);
    assert_eq!(driver.code, 0, "{}", driver.text);
    assert!(driver.text.lines().all(|line| line == "waiting for the user"), "{}", driver.text);
    assert_eq!(status.code, 0, "{}", status.text);
  }

  #[test]
  fn a_session_whose_wait_is_long_wakes_on_the_answer() {
    let project = with(&[("Show it", USER), ("After", FAILS)], [("wait_limit", "1h".into())]);
    let mut driver = project.spawn(&["go", "--session", "s1"]);
    assert!(eventually(|| driver.stdout.text().starts_with("waiting for the user\n")), "{}", driver.stderr.text());

    std::thread::sleep(Duration::from_secs(12));
    assert!(driver.child.try_wait().unwrap().is_none(), "{}", driver.stdout.text());
    project.saga(&["accept"]);

    let woken = finished(driver);
    assert_eq!(woken.code, 2, "{}", woken.text);
    has(&woken.text, "stopped at step 2 of 2, for the agent");
  }

  // When the saga was last worked on and when it counts as idle.
  fn worked(project: &Project) -> (u64, u64) {
    let run = project.saga(&["status", "--worked"]);
    let words: Vec<&str> = run.text.split_whitespace().collect();
    let [_, "worked", at, "until", until] = words[..] else { panic!("{}", run.text) };
    (at.parse().unwrap(), until.parse().unwrap())
  }

  #[test]
  fn an_agent_counts_as_idle_at_the_later_of_its_two_times() {
    let hours = |quiet: u64, waking: u64| [("idle_after", format!("{quiet}h").into()), ("idle_after_waking", format!("{waking}h").into())];
    let left = with(&[("First", FAILS)], hours(1, 3));
    go(&left);
    let (at, until) = worked(&left);
    assert_eq!(until - at, HOUR);

    for (quiet, waking) in [(1, 3), (3, 1)] {
      let woken = with(&[("First", FAILS)], hours(quiet, waking));
      finished(woken.spawn(&["go", "--session", "s1"]));

      let (at, until) = worked(&woken);

      assert!((3 * HOUR - 10_000..=3 * HOUR).contains(&(until - at)), "{} {}: {}", quiet, waking, until - at);
    }
  }

  #[test]
  fn as_many_lines_of_a_failed_check_are_shown_as_the_rule_says() {
    let printing = "printf 'one\\\\ntwo\\\\nthree\\\\n'; exit 1";
    let failing = with(&[("First", &format!(r#"{{ gate = "command_succeed", run = "{printing}" }}"#))], [("shown_lines", 2.into())]);
    let building = with(&[("First", &format!(r#"{{ gate = "agent_build", run = "{printing}" }}"#))], [("shown_lines", 1.into())]);

    let run = go(&failing);
    go(&building);
    go(&building);

    has(&run.text, "expected 0\n  two\n  three\n  (full output");
    let brief = fs::read_to_string(building.root.join("build-brief.txt")).unwrap();
    has(&brief, "Its last build failed: exit status: 1, expected 0\nthree\n");
  }

  #[test]
  fn more_lines_than_saga_showed_before_are_shown_once_the_rule_asks_for_them() {
    let printing = "seq 60; exit 1";
    let failing = with(&[("First", &format!(r#"{{ gate = "command_succeed", run = "{printing}" }}"#))], [("shown_lines", 50.into())]);
    let building = with(&[("First", &format!(r#"{{ gate = "agent_build", run = "{printing}" }}"#))], [("shown_lines", 50.into())]);

    let run = go(&failing);
    go(&building);
    go(&building);

    has(&run.text, "expected 0\n  11\n  12\n");
    has(&run.text, "\n  60\n  (full output");
    let brief = fs::read_to_string(building.root.join("build-brief.txt")).unwrap();
    has(&brief, "expected 0\n11\n12\n");
    has(&brief, "\n60\n");
  }

  #[test]
  fn a_reviewer_is_asked_again_as_often_as_each_rule_says() {
    let points = r#"{ gate = "agent_review", answers = ["Security"] }"#;
    let unquoted = rejecting(&[finding("one", "never there", "certain", "high")]);
    let cases = [
      ("asks_for_verdict", REVIEW, "I looked at it"),
      ("asks_for_quotes", REVIEW, unquoted.as_str()),
      ("asks_for_points", points, r#"{"verdict": "approve", "id": "ID"}"#),
    ];
    for (rule, check, answer) in cases {
      for asks in [0, 1, 3] {
        let project = with(&[("First", check), ("Second", NEEDS_OK)], [(rule, asks.into())]);
        project.write("reviewer.sh", ANSWERS);
        project.answer(answer);

        let run = go(&project);

        assert_eq!(project.lines("heard.txt") as i64, asks + 1, "{} {}: {}", rule, asks, run.text);
      }
    }
  }

  #[test]
  fn each_rule_on_findings_sends_or_drops_its_own_kind_alone() {
    let kinds = [
      ("doubtful_findings", finding("a guess", "a quoted line", "doubtful", "high"), "a guess", "doubtful"),
      ("unproven_findings", finding("no such line", "never there", "certain", "high"), "no such line", "the quoted lines are not in quoted.txt"),
      ("low_harm_findings", finding("a comma", "a quoted line", "certain", "low"), "a comma", "low harm"),
    ];
    let mut all: Vec<String> = kinds.iter().map(|(_, finding, ..)| finding.clone()).collect();
    all.push(finding("a crash", "a quoted line", "certain", "high"));
    for sends in kinds.iter().map(|(rule, ..)| *rule) {
      let value = |rule: &str| toml::Value::from(if rule == sends { "send" } else { "drop" });
      let project = with(&[("Review it", REVIEW)], kinds.each_ref().map(|(rule, ..)| (*rule, value(rule))));
      project.write("reviewer.sh", ANSWERS);
      project.answer(&rejecting(&all));

      let run = go(&project);
      let log = project.saga(&["status", "--saga", "ship", "--agent-output"]).text;

      has(&run.text, "a crash");
      for (rule, _, problem, reason) in &kinds {
        if *rule == sends {
          has(&run.text, problem);
          lacks(&log, &format!("(rule: it works): {reason}"));
        } else {
          lacks(&run.text, problem);
          has(&log, &format!("{problem} (rule: it works): {reason}"));
        }
      }
    }
  }

  #[test]
  fn a_rejection_with_every_finding_dropped_passes_or_counts_as_an_escalation() {
    const WHY: &str = "the reviewer rejected, and saga skipped every finding";
    let left = |value: &str, check: &str| {
      let project = with(&[("Review it", check), ("After", NEEDS_OK)], []);
      let mut config = first();
      let saga = config["saga"].as_table_mut().unwrap();
      saga.insert(String::from("approve_for_me"), true.into());
      saga["rules"].as_table_mut().unwrap().insert(String::from("empty_rejection"), value.into());
      project.write(GLOBAL, &toml::to_string(&config).unwrap());
      project.answer(&rejecting(&[finding("a guess", "a quoted line", "doubtful", "high")]));
      let run = go(&project);
      (project, run)
    };

    for check in [REVIEW, USER] {
      has(&left("pass", check).1.text, "Ship: stopped at step 2 of 2, for the agent\n");
    }
    let (reviewed, run) = left("ask", REVIEW);
    has(&run.text, &format!("Ship: stopped at step 1 of 2, for the agent\nstop: stuck: {WHY}\n"));
    assert_eq!(reviewed.requests(), 0);
    let (signed, run) = left("ask", USER);
    has(&run.text, "Ship: stopped at step 1 of 2, for the user\nstop: sign-off: Review it\n");
    has(&run.text, &format!("  left to the user: {WHY}\n"));
    assert_eq!((signed.requests(), signed.state("ship").as_str()), (1, "user"));
    signed.saga(&["accept"]);
    has(&signed.status("ship"), "step 2 of 2");
  }

  #[test]
  fn with_any_rule_missing_nothing_starts_and_its_name_is_said() {
    for rule in names() {
      let project = with(&[("First", FAILS)], []);
      write(&project, |rules| drop(rules.remove(&rule)));
      project.write("sagas/other.toml", &saga_of("Other", &[("First", FAILS)]));
      let why = format!("{GLOBAL} has no saga.rules.{rule}: run saga init, which adds it\n");

      for args in [&["go"][..], &["go", "--saga", "ship"], &["go", "--session", "s1"], &["issues"], &["remind"], &["status", "--worked"], &["start", "other"]] {
        let run = finished(project.spawn(args));

        assert_eq!(run.code, 2, "{:?}: {}", args, run.text);
        has(&run.text, &why);
      }
      assert!(!project.root.join("ran").exists(), "{}", rule);
      let status = project.saga(&["status"]);
      assert_eq!(status.code, 1, "{}", status.text);
      has(&status.text, "Ship: running step 1 of 1\n");
    }
  }

  #[test]
  fn a_value_a_rule_doesn_t_take_is_refused_by_name() {
    const TIME: &str = "a time such as \"30m\"";
    const FATE: &str = "drop or send";
    let bad: [(&str, toml::Value, &str); 12] = [
      ("check_limit", 30.into(), TIME),
      ("review_limit", "0m".into(), TIME),
      ("build_limit", "1d".into(), TIME),
      ("wait_limit", "h".into(), TIME),
      ("idle_after", "-1m".into(), TIME),
      ("hook_limit", "99999999999999999999h".into(), TIME),
      ("shown_lines", 0.into(), "a whole number of at least 1"),
      ("asks_for_points", toml::Value::from(-1), "a whole number of at least 0"),
      ("doubtful_findings", true.into(), FATE),
      ("unproven_findings", "keep".into(), FATE),
      ("low_harm_findings", "pass".into(), FATE),
      ("empty_rejection", "drop".into(), "pass or ask"),
    ];
    let project = with(&[("First", PASS)], []);
    let refused = |why: String| {
      let run = project.saga(&["go"]);
      assert_eq!(run.code, 2, "{}", run.text);
      has(&run.text, &format!("{GLOBAL}: {why}\n"));
    };
    for (rule, value, takes) in bad {
      set(&project, [(rule, value)]);
      refused(format!("saga.rules.{rule} is not {takes}"));
    }
    set(&project, [("naps", 3.into())]);
    refused(String::from("saga.rules.naps is not a rule"));
    project.write(GLOBAL, "[saga]\nrules = 3\n");
    refused(String::from("saga.rules is not a table"));
  }

  #[test]
  fn a_project_changes_one_rule_and_keeps_the_others() {
    let project = with(&[("First", r#"{ gate = "command_succeed", run = "echo one; echo two; exit 1" }"#)], [("idle_after", "1h".into())]);
    project.write(".saga/config.toml", "[saga.rules]\nshown_lines = 1\n");

    let run = go(&project);

    has(&run.text, "expected 0\n  two\n  (full output");
    let (at, until) = worked(&project);
    assert_eq!(until - at, HOUR);
  }

  #[test]
  fn init_writes_every_rule_and_setting_once() {
    let project = Project::new();
    project.write("sagas/ship.toml", &saga_of("Ship", &[("First", PASS)]));

    let first_run = project.saga(&["init"]);
    let written = fs::read_to_string(project.root.join(GLOBAL)).unwrap();
    let second_run = project.saga(&["init"]);

    has(&first_run.text, &format!("/{GLOBAL}\n"));
    lacks(&second_run.text, GLOBAL);
    assert_eq!(toml::from_str::<toml::Table>(&written).unwrap(), first());
    assert_eq!(fs::read_to_string(project.root.join(GLOBAL)).unwrap(), written);
    let commented = |text: &str| text.lines().filter(|line| line.contains(" = ") && line.contains('#')).count();
    assert_eq!(commented(&written), commented(RULES), "{}", written);
    assert_eq!(project.saga(&["start", "ship"]).code, 0);
    assert_eq!(project.saga(&["go"]).code, 0);
  }

  #[test]
  fn init_adds_what_is_missing_and_leaves_the_rest_as_it_was() {
    let mine = "# mine\n[saga]\nround_cap = 20 # longer\nfeatures = { builder = false }\n\n[saga.rules]\n# slow tests\ncheck_limit = \"2h\"\n\n[project.\"~/work/x\".saga]\nround_cap = 3\n";
    let project = Project::new();
    project.write(GLOBAL, mine);

    let run = project.saga(&["init"]);

    assert_eq!(run.code, 0, "{}", run.text);
    let written = fs::read_to_string(project.root.join(GLOBAL)).unwrap();
    let mut left = written.lines();
    for line in mine.lines() {
      assert!(left.any(|kept| kept == line), "{:?} is gone or moved in:\n{}", line, written);
    }
    let mut expected = first();
    let saga = expected["saga"].as_table_mut().unwrap();
    saga.insert(String::from("round_cap"), 20.into());
    saga["features"].as_table_mut().unwrap().insert(String::from("builder"), false.into());
    saga["rules"].as_table_mut().unwrap().insert(String::from("check_limit"), "2h".into());
    let other: toml::Table = toml::from_str(mine).unwrap();
    expected.insert(String::from("project"), other["project"].clone());
    assert_eq!(toml::from_str::<toml::Table>(&written).unwrap(), expected);
  }

  #[test]
  fn init_adds_what_is_missing_to_a_table_on_one_line_too() {
    let project = Project::new();
    for mine in [
      "saga = { round_cap = 20, rules = { check_limit = \"2h\" } }\n",
      "saga = { round_cap = 20 }\n",
      "[saga]\nround_cap = 20\nrules = { check_limit = \"2h\" }\n",
    ] {
      project.write(GLOBAL, mine);
      let mut expected = first();
      expected["saga"].as_table_mut().unwrap().insert(String::from("round_cap"), 20.into());
      if mine.contains("2h") {
        expected["saga"]["rules"].as_table_mut().unwrap().insert(String::from("check_limit"), "2h".into());
      }

      let run = project.saga(&["init"]);

      assert_eq!(run.code, 0, "{}", run.text);
      let written = fs::read_to_string(project.root.join(GLOBAL)).unwrap();
      assert_eq!(toml::from_str::<toml::Table>(&written).unwrap(), expected, "{}", written);
    }
  }

  #[test]
  fn init_writes_the_reviewer_into_a_table_on_one_line_and_keeps_the_rest() {
    let project = Project::new();
    project.remove(".saga/config.toml");
    project.write(GLOBAL, "saga = { round_cap = 27, rules = { check_limit = \"3s\" } }\n");

    let mut child = project.command(&["init"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    child.stdin.as_mut().unwrap().write_all(b"cat\n").unwrap();
    let run = Run::from(child.wait_with_output().unwrap());

    assert_eq!(run.code, 0, "{}", run.text);
    let written: toml::Table = toml::from_str(&fs::read_to_string(project.root.join(GLOBAL)).unwrap()).unwrap();
    let saga = &written["saga"];
    let kept = (saga["round_cap"].as_integer(), saga["rules"]["check_limit"].as_str(), saga["hooks"]["read"].as_str(), saga["rules"]["shown_lines"].as_integer());
    assert_eq!(kept, (Some(27), Some("3s"), Some("cat"), Some(40)));
  }

  #[test]
  fn a_session_waits_as_long_as_the_project_it_drives_says_wherever_it_starts() {
    let project = Project::new();
    set(&project, []);
    project.write(".saga/config.toml", "[saga]\nhooks.read = \"sh reviewer.sh\"\nrules.wait_limit = \"1s\"\n");
    project.write("sagas/ship.toml", &saga_of("Ship", &[("Show it", USER)]));
    assert_eq!(project.saga(&["start", "--session", "s1", "ship"]).code, 0);
    let elsewhere = Project::new();

    let run = finished(running(project.command(&["go", "--session", "s1"]).current_dir(&elsewhere.root)));

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(!run.text.is_empty() && run.text.lines().all(|line| line == "waiting for the user"), "{}", run.text);
  }

  #[test]
  fn an_answer_after_one_project_s_wait_wakes_nobody_while_the_session_waits_for_another() {
    let (brief, long, elsewhere) = (Project::new(), Project::new(), Project::new());
    let shared = |project: &Project, args: &[&str]| {
      let mut command = project.command(args);
      command.env("XDG_STATE_HOME", brief.root.join("state-home")).env("XDG_CONFIG_HOME", brief.root.join("config-home"));
      command
    };
    set(&brief, []);
    for (project, limit) in [(&brief, "1s"), (&long, "1h")] {
      project.write(".saga/config.toml", &format!("[saga]\nhooks.read = \"sh reviewer.sh\"\nrules.wait_limit = \"{limit}\"\n"));
      project.write("sagas/ship.toml", &saga_of("Ship", &[("Show it", USER), ("After", FAILS)]));
      let started = Run::from(shared(project, &["start", "--session", "s1", "ship"]).output().unwrap());
      assert_eq!(started.code, 0, "{}", started.text);
    }
    let mut driver = running(shared(&elsewhere, &["go", "--session", "s1"]).current_dir(&elsewhere.root));
    std::thread::sleep(Duration::from_secs(3));

    let accepted = Run::from(shared(&brief, &["accept"]).output().unwrap());
    std::thread::sleep(Duration::from_secs(2));
    let waits = driver.child.try_wait().unwrap().is_none();
    let status = Run::from(shared(&brief, &["status"]).output().unwrap());
    shared(&long, &["accept"]).output().unwrap();
    let woken = finished(driver);

    assert!(waits, "{}{}", accepted.text, woken.text);
    has(&status.text, "step 2 of 2");
    assert_eq!(woken.code, 2, "{}", woken.text);
    has(&woken.text, "stopped at step 2 of 2, for the agent");
  }

  #[test]
  fn a_wait_for_a_time_goes_on_alone_once_the_wait_for_the_user_is_over() {
    const TIMED: &str = "{ gate = \"command_succeed\", run = \"exit 0\" }\nnot_before = \"2099-01-01 00:00\"";
    let (brief, timed, elsewhere) = (Project::new(), Project::new(), Project::new());
    let shared = |project: &Project, args: &[&str]| {
      let mut command = project.command(args);
      command.env("XDG_STATE_HOME", brief.root.join("state-home")).env("XDG_CONFIG_HOME", brief.root.join("config-home"));
      command
    };
    set(&brief, []);
    brief.write(".saga/config.toml", "[saga]\nhooks.read = \"sh reviewer.sh\"\nrules.wait_limit = \"1s\"\n");
    for (project, steps) in [(&brief, [("Show it", USER), ("After", FAILS)]), (&timed, [("Later", TIMED), ("After", FAILS)])] {
      project.write("sagas/ship.toml", &saga_of("Ship", &steps));
      let started = Run::from(shared(project, &["start", "--session", "s1", "ship"]).output().unwrap());
      assert_eq!(started.code, 0, "{}", started.text);
    }
    let mut driver = running(shared(&elsewhere, &["go", "--session", "s1"]).current_dir(&elsewhere.root));

    let told = eventually(|| driver.stdout.text().contains("waiting until 2099-01-01 00:00\n"));
    let accepted = Run::from(shared(&brief, &["accept"]).output().unwrap());
    std::thread::sleep(Duration::from_secs(2));

    assert!(told, "{}", driver.stdout.text());
    assert_eq!(accepted.code, 0, "{}", accepted.text);
    assert!(driver.child.try_wait().unwrap().is_none(), "{}", driver.stdout.text());
  }

  #[test]
  fn a_brief_can_name_what_the_last_review_of_the_step_found() {
    let project = with(&[("Review it", REVIEW), ("Review again", REVIEW)], []);
    let brief = "reviewer.brief = '''\nStep {step}\n\nFound before:\n{last_findings}\n\nunlock id: {id}\n'''\nreviewer.for_the_user";
    project.write(
      "config-home/saga/prompts.toml",
      &format!("{brief} = \"\"\nreviewer.no_verdict = \"{{brief}}\"\nreviewer.quote_not_found = \"{{brief}}\"\nreviewer.points_missing = \"{{brief}}\"\n"),
    );
    project.write("reviewer.sh", ANSWERS);
    let read = |number: usize| fs::read_to_string(project.root.join(format!("brief-{number}.txt"))).unwrap();
    let line = |problem: &str| format!("- high harm, certain: quoted.txt:1: {problem} (rule: it works)\n");

    project.answer(&rejecting(&[finding("one", "a quoted line", "certain", "high"), finding("two", "a quoted line", "certain", "high")]));
    go(&project);
    project.answer(&rejecting(&[finding("three", "a quoted line", "certain", "high")]));
    go(&project);
    project.answer(r#"{"verdict": "approve", "id": "ID"}"#);
    go(&project);

    assert!(read(1).starts_with("Step 1\n\nunlock id: "), "{}", read(1));
    assert!(read(2).starts_with(&format!("Step 1\n\nFound before:\n{}{}\nunlock id: ", line("one"), line("two"))), "{}", read(2));
    assert!(read(3).starts_with(&format!("Step 1\n\nFound before:\n{}\nunlock id: ", line("three"))), "{}", read(3));
    assert!(read(4).starts_with("Step 2\n\nunlock id: "), "{}", read(4));
  }

  #[test]
  fn a_review_that_ended_without_an_answer_found_nothing_for_the_next_brief() {
    let project = with(&[("Review it", REVIEW)], [("review_limit", "1s".into())]);
    let brief = "reviewer.brief = \"Found before: {last_findings}.\\nunlock id: {id}\"\nreviewer.for_the_user = \"\"";
    let again = ["no_verdict", "quote_not_found", "points_missing"].map(|entry| format!("reviewer.{entry} = \"{{brief}}\"\n")).concat();
    project.write("config-home/saga/prompts.toml", &format!("{brief}\n{again}"));
    project.write("reviewer.sh", &format!("{ANSWERS}while [ -f slow ]; do sleep 0.05; done\n"));
    project.answer(r#"{"verdict": "approve", "id": "none"}"#);
    project.write("slow", "");
    has(&go(&project).text, "review timed out");
    project.remove("slow");
    let before = project.lines("heard.txt");

    project.answer(r#"{"verdict": "approve", "id": "ID"}"#);
    let run = go(&project);

    let next = fs::read_to_string(project.root.join(format!("brief-{}.txt", before + 1))).unwrap();
    assert!(next.starts_with("Found before: .\n"), "{}{}", next, run.text);
  }
}
