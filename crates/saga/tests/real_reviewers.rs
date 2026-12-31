// Calls real models, so it runs on request only:
// SAGA_REAL_REVIEWERS='<a read hook on each line>' cargo test -p saga --test real_reviewers -- --ignored --nocapture
// SAGA_REAL_RUNS sets how often each is asked, 5 when unset.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

const POINTS: [&str; 6] = ["Correctness", "Bad input", "Security", "Tests", "Documentation", "Simplicity"];

const TOTAL: &str = "#!/bin/sh\n# Prints the sum of the whole numbers in the file $1, one on each line.\nsum=0\nwhile read -r number; do\n  sum=$((sum + number))\ndone < \"$1\"\necho \"$sum\"\n";

const TEST: &str = "#!/bin/sh\nprintf '1\\n2\\n' > numbers.txt\ntest \"$(sh total.sh numbers.txt)\" = 3\n";

const README: &str = "# Total\n\n`sh total.sh <file>` prints the sum of the whole numbers in a file, one on each line.\n";

// Keeps each brief in heard/<n> and its reply in replied/<n>. With `hidden` there, a brief goes out without its points until saga asks for the missing ones.
const REVIEWER: &str = r#"mkdir -p .saga/heard .saga/replied
n=$(($(ls .saga/heard | wc -l) + 1))
cat > .saga/heard/$n
cp .saga/heard/$n .saga/brief
if [ -f .saga/hidden ] && ! grep -q '^Your reply left points' .saga/brief; then
  sed -E -e '/^- (Correctness|Bad input|Security|Tests|Documentation|Simplicity)$/d' -e '/^Answer each of these points/d' -e '/^To approve or reject, the JSON line below/d' .saga/heard/$n > .saga/brief
fi
sh -c "$(cat .saga/hook)" < .saga/brief | tee .saga/replied/$n
"#;

struct Asked {
  complete_at_first: bool,
  readable_at_first: bool,
  complete: bool,
  follow_ups: usize,
}

// Whether the JSON line a reply ends with answers every point. Saga says itself whether it could read that line.
fn answers_every_point(reply: &str) -> bool {
  let last = reply.lines().rev().find(|line| !line.trim().is_empty()).unwrap_or_default();
  let answer: serde_json::Value = serde_json::from_str(last).unwrap_or_default();
  let answers = answer.get("answers").and_then(|answers| answers.as_array()).cloned().unwrap_or_default();
  let part = |answer: &serde_json::Value, name: &str| String::from(answer.get(name).and_then(|part| part.as_str()).unwrap_or_default().trim());
  let answered = |point: &str| {
    answers
      .iter()
      .any(|answer| part(answer, "point").eq_ignore_ascii_case(point) && !part(answer, "checked").is_empty() && !part(answer, "found").is_empty())
  };
  POINTS.iter().all(|point| answered(point))
}

fn review(hook: &str, hidden: bool, number: usize) -> Asked {
  let root: PathBuf = std::env::temp_dir().join(format!("saga-real-{}-{}-{}", std::process::id(), hidden, number));
  let _ = fs::remove_dir_all(&root);
  let write = |path: &str, text: &str| {
    fs::create_dir_all(root.join(path).parent().unwrap()).unwrap();
    fs::write(root.join(path), text).unwrap();
  };
  let listed = POINTS.map(|point| format!("\"{}\"", point)).join(", ");
  let prompt = "Review total.sh with its test and README.md. Open every file";
  write(
    "sagas/real.toml",
    &format!("version = 1\nname = \"Real\"\n\n[[step]]\nprompt = \"{}\"\ncheck = {{ gate = \"agent_review\", answers = [{}] }}\n", prompt, listed),
  );
  write(".saga/config.toml", "[saga]\nhooks.read = \"sh .saga/reviewer.sh\"\n");
  write("config-home/saga/prompts.toml", include_str!("../../../library/prompts.toml"));
  write("config-home/saga/config.toml", include_str!("../../../library/rules.toml"));
  write(".saga/reviewer.sh", REVIEWER);
  write(".saga/hook", hook);
  write("total.sh", TOTAL);
  write("test.sh", TEST);
  write("README.md", README);
  if hidden {
    write(".saga/hidden", "");
  }
  let saga = |args: &[&str]| {
    let mut command = Command::new(env!("CARGO_BIN_EXE_saga"));
    command.env_remove("SAGA_CHECK").env_remove("SAGA_STATE").args(args).current_dir(&root);
    let output = command.env("XDG_STATE_HOME", root.join("state-home")).env("XDG_CONFIG_HOME", root.join("config-home")).output().unwrap();
    format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr))
  };
  saga(&["start", "real"]);
  let run = saga(&["go"]);
  let log = fs::read_to_string(root.join(".saga/agents/real.log")).unwrap_or_default();
  let heard = fs::read_dir(root.join(".saga/heard")).map_or(0, |briefs| briefs.count());
  let kept = |path: String| fs::read_to_string(root.join(".saga").join(path)).unwrap_or_default();
  let first_ended = log.lines().find_map(|line| line.strip_prefix("run: ended ")).and_then(|line| line.split_once(' ')).map(|(_, outcome)| outcome);
  let timed_out = heard == 1 && run.contains("review timed out");
  let readable_at_first = !timed_out && first_ended.is_some_and(|outcome| outcome != "no verdict");
  let complete_at_first = readable_at_first && answers_every_point(&kept(String::from("replied/1")));
  let follow_ups = (2..=heard).filter(|number| kept(format!("heard/{}", number)).starts_with("Your reply left points")).count();
  let answered = POINTS.iter().filter(|point| log.contains(&format!("\nsaga: answer: \"{}\": ", point))).count();
  let complete = answered == POINTS.len();
  if !complete {
    println!("{}\n{}", run, log);
  }
  fs::remove_dir_all(&root).unwrap();
  Asked {
    complete_at_first,
    readable_at_first,
    complete,
    follow_ups,
  }
}

#[test]
#[ignore = "calls real models, which costs money and time"]
fn real_reviewers_answer_every_point_at_first_or_when_asked_again() {
  let hooks = std::env::var("SAGA_REAL_REVIEWERS").expect("SAGA_REAL_REVIEWERS names a read hook on each line");
  let runs: usize = std::env::var("SAGA_REAL_RUNS").map_or(5, |runs| runs.parse().unwrap());
  let hooks: Vec<&str> = hooks.lines().filter(|line| !line.trim().is_empty()).collect();
  assert!(!hooks.is_empty() && runs > 0, "SAGA_REAL_REVIEWERS names no read hook, or SAGA_REAL_RUNS is 0");
  let mut left_open = Vec::new();
  for hook in hooks {
    let first: Vec<Asked> = (0..runs).map(|number| review(hook, false, number)).collect();
    let hidden: Vec<Asked> = (0..runs).map(|number| review(hook, true, number)).collect();
    let looped: Vec<&Asked> = hidden.iter().filter(|asked| asked.follow_ups > 0).collect();
    let completed = looped.iter().filter(|asked| asked.complete).count();
    let count = |held: fn(&Asked) -> bool| first.iter().filter(|asked| held(asked)).count();
    println!("{}", hook);
    println!(
      "  first reply complete: {} of {}, readable: {}, complete in the end: {}",
      count(|asked| asked.complete_at_first),
      runs,
      count(|asked| asked.readable_at_first),
      count(|asked| asked.complete)
    );
    println!(
      "  sent back for missing points: {} of {} with the points hidden at first, completed: {}, follow-ups each: {:?}",
      looped.len(),
      runs,
      completed,
      looped.iter().map(|asked| asked.follow_ups).collect::<Vec<usize>>()
    );
    if looped.is_empty() || completed < looped.len() {
      left_open.push(hook);
    }
  }
  assert!(left_open.is_empty(), "the loop did not complete each answer of {:?}", left_open);
}
