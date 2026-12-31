# Gates

Every step of a saga waits behind a gate, and the agent moves on only once the gate opens.
This page says how each gate opens, what a reviewer or builder is sent and must answer, and how each run is recorded and shown.

A step names its gate in `check`:

```toml
[[step]]
prompt = "Make the tests pass"
check = { gate = "command_succeed", run = "scripts/check test" }

[[step]]
prompt = "Review the change"
check = { gate = "agent_review" }
```

## The seven gates

```toml
check = { gate = "command_succeed", run = "cargo fmt --check" }                       # format
check = { gate = "command_succeed", run = "scripts/check test" }                      # tests pass
check = { gate = "command_succeed", run = "! scripts/check test" }                    # tests fail first
check = { gate = "command_succeed", run = "grep -c TODO src/main.rs; test $? -le 1", output = "0" }  # a count is zero
check = { gate = "file_exists", path = ".saga/probe.md" }                             # a file is there
check = { gate = "file_updated", path = ".saga/decisions.md" }                        # a file was written this step
check = { gate = "file_sections", path = "README.md", sections = ["## Install", "## Usage"] }  # a file holds each heading
check = { gate = "agent_review" }                                                     # the reviewer approves
check = { gate = "agent_review", answers = ["Correctness", "Security"] }              # and answers each point
check = { gate = "agent_build", run = "scripts/check lint && scripts/check test" }    # the builder writes, the check decides
check = { gate = "user_review" }                                                      # the user signs off
```

[Sagas](sagas.md#what-a-check-holds) states what each check may hold.

## Who opens a gate

A gate is a lock that opens only on its key, and only the gate's opener can produce that key.
It opens only when its condition holds, never on a failure.

| Gate | Opened by | Key | How the key reaches the lock |
| --- | --- | --- | --- |
| command gate | Saga | a one-time unlock id issued to the check's runner | the runner presents it when the check exits 0 |
| agent review gate | the reviewer `hooks.read` runs | a one-time unlock id saga holds while the reviewer runs | Saga presents it with the JSON line the reviewer ends its reply with |
| agent builder gate | Saga, once the builder `hooks.write` runs has ended | a one-time unlock id issued to the check's runner | the runner presents it when the step's check exits 0 after the builder |
| user gate | the user | the id of the question the stop asks | the window's Accept or Reject runs `saga accept --id <id>` or `saga reject --id <id> <reason>` |

All gates share one lock interface, read from one gate router in `crates/saga/src/gates/`, so each is as hard to get past as the others:

1. Saga takes the gate's lock and issues a one-time id, storing only its hash.
2. The opener presents the id through one unlock function.
3. The outcome is applied in one state write, and the lock is released.

- While a check or review runs, every command that would change its entry exits 2 naming it, as [One entry at a time](sagas.md#one-entry-at-a-time) states. `status` and the window read on.
- The agent never sees a gate's id, which is not the id of a question for the user. Saga prints none where the agent works and keeps only hashes in `.saga/`.

## Command gates

A command gate is a `command_succeed`, `file_exists`, `file_updated` or `file_sections` step.

- A run, as [`saga go`](commands.md#saga-go) states, runs the check itself, under the gate's lock for the whole run.
- The check runs as its own process group, bounded by [`check_limit`](config.md#rules). A timed-out check rejects with `check timed out` rather than counting as a failing exit.
- A check that times out leaves nothing running: saga stops its group and every process it started, also one that made a group of its own, as `timeout` does. The same holds for a reviewer or a builder past its limit.
- Every result, pass or fail, goes through the unlock.
- A check ends when its command exits. Saga stops any process the command left running in its group, so a background process never holds the check open.
- A check can read saga but never change it: every command that writes a saga exits 2 with `a check cannot change a saga` from inside a check.

## User gates

A user gate is a `user_review` step, `check = { gate = "user_review" }`.
A user gate is the only thing in saga that asks the user.
A run reaching it stops with a `sign-off` question, which the user answers with Accept or Reject as [Stops](commands.md#stops) states.

### Approve for me

With `approve_for_me = true`, a run reaching a user gate asks the reviewer first, so the work goes on while the user is away. It is off unless the user's global `config.toml` sets it, as [Every setting](config.md#every-setting) states.

The review is an agent review gate's in every way, its `hooks.read` command, brief, answer, asking again and log included.
The brief gains one line after its first, which tells the reviewer it answers for the user:

| The reviewer's answer | What happens |
| --- | --- |
| `approve` | the step passes and the run goes on |
| `reject` with any finding that stands | the findings go to the agent, and the `saga go` after it fixes them asks the reviewer again |
| `escalate` | the step asks the user, with the reviewer's reason |
| no answer, a time out, no `hooks.read` command set, or a rejection that reaches the round cap | the step asks the user, with that as the reason |

- A step left to the user, and a step the user has answered once, stays the user's: the reviewer is never asked about it again. So it never approves what the user rejected.
- A step with `check = { gate = "user_review", user_only = true }` always asks the user. Put it on anything that cannot be undone. `user_only` on any other gate makes the saga invalid.
- A change to the setting applies at the next `saga go`. A step already waiting for the user goes to the reviewer then, unless it was left to them.
- A request another tool files, such as a locked file, is no step, so the reviewer never answers it.
- The setting never presses Accept. Whoever can edit the user's global config can change it, as any setting there.

## Agent review gates

An agent review gate is an `agent_review` step, `check = { gate = "agent_review" }`.
A run hands the work to the reviewer the user names in their saga config, so the working agent never picks its own reviewer:

```toml
[saga]
hooks.read = "via claude --read-only"
```

[Recommended config](config.md#recommended-config) holds a whole config to start from.

### Naming the reviewer

- The saga config is the person's. It is read from the global `config.toml` and the project's `.saga/config.toml`, as [Where saga finds its config](config.md#where-saga-finds-its-config) states, and the most specific `hooks.read` counts.
- Saga runs the command through `sh -c` in the project folder.
- Saga reads the reviewer from there alone. A saga file holding `reviewer` is invalid as any unknown key is, and no environment variable names one.

`hooks.read` names a command, never a reviewer session. A reviewer that wants to keep a session, or any file, has a folder for it:

- A run starts the command with `SAGA_REVIEW_DIR` set to `review/<saga>/` in saga's own state folder for the project, `$XDG_STATE_HOME/saga/<project>/`.
- Saga creates that folder, and clears it whenever the saga starts over.
- The starter set's reviewers do not use it. Via keeps their conversation for the project, in a folder of its own.
- `SAGA_REVIEW_DIR` sits outside the project rather than in the tree the agent under review edits, so the agent never writes the reviewer's session.

When no reviewer can be named, a run reaching the step stops before issuing any id:

| What is wrong | It prints |
| --- | --- |
| no config file sets `hooks.read`, or it holds only whitespace | `no read hook set: run saga init or add saga.hooks.read to <path>` |
| a config file cannot be read for any other reason, or is not valid TOML | `cannot read <path>: <reason>` |
| it holds a `saga` that is not a table | `cannot read <path>: <reason>` |
| `saga` holds a key other than `hooks`, `rules`, `round_cap`, `remind_after`, `features`, `kinds` and `approve_for_me`. `agents`, `agent_review`, `agent_build` and `issues` directly in it are refused too | the same, named as `saga.<key> is not a saga setting` |
| `hooks.read` is not a string, a list included | the same, named as `saga.hooks.read is not a command` |

### One reviewer

- A review step hands the work to one reviewer, whatever command `hooks.read` holds. Saga never looks inside the command, so it knows no agent, model or effort.
- `review_limit`, one of the [rules](config.md#rules), bounds the whole review, from the reviewer's start to its last answer. When it passes, saga stops the reviewer and the review rejects with `review timed out`.
- A review whose run dies leaves its reviewer running, and the next command that takes the lock takes the review over, as [Reviews](commands.md#reviews) states.

### Placeholders in a command

A configured command can pass the folder it is given as an argument:

```toml
[saga]
hooks.read = "via claude --read-only --add-dir {review_dir}"
```

- Each placeholder is the lowercased name of a `SAGA_*` variable the command's run is given, in braces.
  `hooks.read` takes `{review_dir}`, `hooks.write` takes `{build_dir}`, and `hooks.after_read`, `hooks.after_write`, `hooks.issues` and `hooks.remind` take none.
- Saga expands a placeholder only as a run starts, to that run's own value: `review/<saga>/` or `.saga/build/<saga>/`. The value is written single-quoted as one word, then the command runs through `sh -c`.
- Every other command reading the saga config, `saga init` and `saga issues` included, reads each configured command as written, since the values differ by saga.

Each mistake exits 2 at any command reading the saga config.
`<key>` is `hooks.read`, `hooks.write`, `hooks.after_read`, `hooks.after_write`, `hooks.issues` or `hooks.remind`:

| Mistake | It prints |
| --- | --- |
| any other `{<name>}` | `cannot read <path>: saga.<key> uses {<name>}, which is not <names>`, `<names>` being the names that key takes joined by ` or `, as `review_dir`, or `nothing` for `hooks.issues` and `hooks.remind` |
| one that is not a whole word of its own outside every quote, as `"{review_dir}"` or `--dir={build_dir}` | `cannot read <path>: saga.<key> uses {<name>} inside quotes or a larger word, which saga writes only as a whole word` |

### The brief

The reviewer reads its brief on standard input. It is `reviewer.brief` of [`prompts.toml`](config.md#prompts), or the step's own `reviewer_brief`, with saga's facts in its places. Saga adds no word to it.

A reply can be read only with the unlock id, so a brief without `{id}` starts no reviewer. Everything else, where to look, how to judge and what an answer looks like, is the text's, and yours to change.
When the review rejects, saga gives the findings to the working agent, so the brief says nothing to that agent.

The text `saga init` writes names no place to start reading, such as `git diff --stat`. Three reviews of one passed step's brief in fresh sessions with such a line took a median of 90,197 input tokens, new and cached together, against 67,400 for three without it, so it was left out.

### The changes file

Before each review, saga writes what changed to a changes file, one for each repository, in `.saga/review/<saga>/`, so a reviewer that cannot run git still sees all of it. The brief names each file by its path from the project folder.

- The repositories are those in `.saga/repos`, one `<path> [<base>]` a line, its path relative to the project folder and holding no space. Without that file, or with an empty one, it is the repository the project is in. A project in none gets no file.
- Each file holds the list of files not committed, then every edit and new file not committed, then every commit not pushed, `HEAD --not --remotes`, newest first. A commit on any remote branch counts as pushed. A file git ignores is left out.
- `<base>` names a commit to start from instead, as `<base>..HEAD`.
- A repository with no remote and no `<base>` gives no commits, and the file says so.
- When git fails for any of them, the review does not start: saga exits 2 with `cannot read the changes of <path>` and git's reason. The files never pass a failure off as no changes.
- Saga never changes a repository's index or files to do this, and clears the folder before it writes.

### The answer

The reviewer prints its reply on standard output and ends it with one JSON line, its only way to answer:

```json
{"verdict": "reject", "id": "<id>", "findings": [{"rule": "A second start never loses a project", "at": "src/a.rs:3", "lines": "let _ = sent;", "problem": "a failed send is dropped", "level": "certain", "harm": "high"}]}
```

| Key | Goes with | Holds |
| --- | --- | --- |
| `verdict` | every answer | `approve`, `reject` or `escalate` |
| `id` | every answer | the unlock id the brief named |
| `findings` | `reject` | a list, each finding an object holding the six strings `rule`, `at`, `lines`, `problem`, `level` and `harm`, none of them blank, as [What a finding holds](#what-a-finding-holds) states |
| `reason` | `escalate` | a string, the reason only the user can decide |
| `answers` | `approve` and `reject`, when the step lists points | a list, each answer an object holding `point`, `checked` and `found`, as [Points a review must answer](#points-a-review-must-answer) states |

- Every key but `answers` is required for its verdict and no other key is allowed.
- a `reject` left with no finding is presented as `escalate` with `the reviewer rejected without findings`, so a reject never records a blank finding.
- The answer is the last line that is not blank, parsed with serde_json against one schema. JSON quoted earlier in the reply never counts.
- When the reviewer exits, saga reads that line once its output ends, or `OUTPUT_GRACE`, set in `crates/saga/src/gates/check.rs`, after the exit when a child it left still holds the output open.

Anything else is no answer: text, a code fence after the JSON line, a JSON line that does not parse, one naming another id, a verdict, level or harm saga does not know, a missing key or an extra one, or a finding with a blank part. Saga then asks again, as often as [`asks_for_verdict`](config.md#rules) says:

- It runs the same `hooks.read` command again with `reviewer.no_verdict` on standard input, which holds the whole brief again with the same id. So a reviewer that remembers nothing can answer as well as one that resumes its session. Saga reads that reply's last line the same way.
- Only when the last follow-up also gives no answer, or `review_limit` passes first, does saga present `escalate` with `the reviewer gave no answer`.
- When that last run also exited with a failure, the reviewer itself broke, and the reason says so: `the reviewer failed: <line>`. `<line>` is the last thing it printed, such as `There's an issue with the selected model`, or the last line of its standard error when it printed nothing else, or `it printed nothing`. Blank lines and lines that open with `{` are passed over. The window's log shows the same reason.

### Points a review must answer

An approval alone doesn't say what was looked at. A step can list the points its review must answer, and saga holds the reviewer to them:

```toml
[[step]]
prompt = "Review the change. Open every file it touches"
check = { gate = "agent_review", answers = ["Correctness", "Security"] }
```

The brief lists the points, and the reviewer's JSON line answers each one, also when nothing is wrong:

```json
{"verdict": "approve", "id": "<id>", "answers": [{"point": "Correctness", "checked": "opened src/a.rs and ran its tests", "found": "nothing"}, {"point": "Security", "checked": "opened src/a.rs", "found": "nothing"}]}
```

| Part | What it holds |
| --- | --- |
| `point` | the point, as the step lists it; upper and lower case and spaces at its ends don't count |
| `checked` | what the reviewer opened or ran for it |
| `found` | what it found, also when that is nothing |

An answer is complete once every point the step lists has both `checked` and `found`, neither of them blank. Saga sees that they are there, not that they are true.
When a point has no such answer, saga asks again:

1. It runs the same `hooks.read` command again. Standard input is `reviewer.points_missing`, which names only the points still missing, as does the brief in it.
2. What the reviewer answered before is kept, so the next reply needs only the missing points. The findings of every reply count together: an `approve` that follows a `reject` drops none of them.
3. It repeats this until every point has an answer. Then the verdict counts, a `reject` with its findings and an `approve` as a pass.
4. After as many follow-ups as [`asks_for_points`](config.md#rules) says, saga stops asking. The step is [stuck](commands.md#stuck-steps) with `no answer to <points>`, and the findings so far after it, which the agent tells the user. It never passes.

- Asking again is no review round, so it takes nothing from the round cap. All of it is within the one `review_limit` of the review. When that passes after a first reply, the step is stuck in the same way.
- A follow-up whose reply can't be read counts as one that answered nothing.
- An `escalate` needs no answers, since the step is stuck anyway.
- A quote saga can't find goes back first, as [Which findings stand](#which-findings-stand) states, and the points after it.
- An answer to a point the step doesn't list is passed over, and so is every answer to a step that lists none.
- Under the output of the run that decided the review, saga writes each answer to the agent log, `saga: answer: <point>: <checked>; <found>`, in the order of the step's points. A finding from an earlier reply follows as `saga: kept: <finding>`. The window draws both under the result.

### Reviewers that work

Each of these reads the brief on standard input and prints its reply:

| Reviewer | `hooks.read` |
| --- | --- |
| Claude Code or Codex, read-only, through the starter set's via targets | `via claude --read-only` or `via codex --read-only` |
| Claude Code by itself | `claude -p` |
| Gemini CLI, which answers once and exits when its input is piped | `gemini` |
| opencode, handed the brief as its message | `opencode run "$(cat)"`, or `sh <script>` naming a project script that holds it |

Both targets are in `library/via.toml`. [Via](https://github.com/whaaaley/via) is a separate tool that runs a command under one shared set of flags, so install it first, along with `jq`, then copy the targets into `~/.config/via/via.toml`. `--read-only` holds either agent read-only, its shell included.

- Each keeps one conversation for the project, so the reviewer remembers its earlier reviews in every step, round and saga. Via keeps its id in `~/.local/state/via/keep.toml`, and deleting its line there starts a new one.
- Both take `--model` and `--effort`. Via refuses any other flag, so none can loosen the read-only limits.

### What a finding holds

A reviewer shows its evidence, so a finding that cites a line that is not there, or that its own author could not confirm, never costs a round:

| Part | What it holds |
| --- | --- |
| `rule` | what the lines break, in the reviewer's words: a rule of the project by its title, what the step asks for, or, for a bug, what the code must do |
| `at` | the file, then `:` and the line or `<first>-<last>`, as `src/a.rs:3`; the path is read from the project folder, or as it stands when absolute |
| `lines` | the lines of that file the finding rests on, copied as they stand |
| `problem` | what is wrong with them |
| `level` | how sure the reviewer is, never how much the finding matters |
| `harm` | what the problem would do if the finding is right, never how sure the reviewer is |

| Level | When the reviewer picks it |
| --- | --- |
| `certain` | the quoted lines alone show it, to anyone reading them beside the rule |
| `likely` | it follows from the quoted lines and something else the reviewer read or worked out |
| `doubtful` | the reviewer could not confirm it: a guess, a question or a taste |

| Harm | What happens if the finding is right |
| --- | --- |
| `high` | work or data is lost, a result is wrong, the program crashes, or something is open to attack |
| `medium` | some case misbehaves or misleads, or a promised test or document is missing |
| `low` | nobody using it would notice: wording, style or tidiness |

- The reviewer learns these words from the brief in [`prompts.toml`](config.md#prompts). Saga itself reads only the six keys and the values in the two tables.
- Saga writes a finding as one line wherever it shows one, `<harm> harm, <level>: <at>: <problem> (rule: <rule>)`, a newline inside a part joined into a space. The harm and level come first, in saga's own words, so a reader finds them whatever the reviewer wrote.
- Saga orders the findings that stand by harm, `high` first and `low` last, and keeps the reviewer's order within each. Numbers follow that order.
- Skipped findings are listed in the order saga set them aside: the `doubtful` ones, then those whose quote was not found, each group by harm the same way.
- A `low` finding sends the step back like any other, unless `low_harm_findings` says `drop`.

### Which findings stand

Only findings that stand reach the agent. Saga decides on each in this order, by the [rules](config.md#rules) `saga init` writes:

1. A `doubtful` one is skipped, its reason `doubtful`, unless `doubtful_findings` says `send`. With `low_harm_findings` on `drop`, one of low harm is skipped as `low harm`.
2. Saga looks for the quoted lines in the file `at` names: the same lines in the same order, one after the other. It compares each without the spaces at its start and end, and passes over blank lines on both sides. The line number is not compared, since it may be off.
3. A quote it cannot find sends the review back to the same reviewer, by the same `hooks.read` command, with `reviewer.quote_not_found` naming each such finding. The answer to it replaces the first one whole.
4. A finding whose quote is still not found is skipped, its reason `the quoted lines are not in <file>`, unless `unproven_findings` says `send`. When the follow-up gives no answer, the first answer counts and its findings with no quote found are skipped so.
5. Every other one stands, `certain` or `likely`. The level goes with it, so the agent knows which to look at twice.

- A reviewer is sent back for its quotes as often as `asks_for_quotes` says, for a reply saga cannot read as often as `asks_for_verdict` says, and for [points it left out](#points-a-review-must-answer) as often as `asks_for_points` says, all within the one `review_limit` of its review.
- A step none of whose findings stand passes, as an approval does, and the output says how many were skipped. With `empty_rejection` on `ask`, it counts as `escalate` instead, with the reason `the reviewer rejected, and saga skipped every finding`.
- Under the output of the run that decided it, saga writes one line in the agent log for each skipped finding, `saga: skipped: <finding>: <reason>`. The reviewer's own answer above keeps each finding whole.
- `review timed out` and `review interrupted` are saga's own words, not a reviewer's finding, so they always stand.
- A review another command takes over, as [Reviews](commands.md#reviews) states, skips `doubtful` findings and those already skipped. Nobody is left to ask about a quote, so each of the others stands, unless saga had asked this reviewer for its quotes before: then one whose quote is still not found is skipped as in a watched review.

## Agent builder gates

An agent builder gate is an `agent_build` step, `check = { gate = "agent_build", run = "<command>" }`.
Its work goes to the builder the user sets as `hooks.write`, beside the reviewer. The agent working the saga manages it, while another agent, such as a local model, writes the code:

```toml
[saga]
hooks.read = "via claude --read-only"
hooks.write = 'opencode run "$(cat)"'
```

- A run reaching the step, or on a running fix of one, hands it to the `hooks.write` command before running its check, so the working agent never writes that step's code itself.
- The command runs through `sh -c` in the project folder with `SAGA_BUILD_DIR` set to `.saga/build/<saga>/`. Saga creates that folder and clears it whenever the saga starts over, so a builder keeps its own session there as a reviewer does in `SAGA_REVIEW_DIR`.
- The builder reads its brief on standard input: `builder.brief` of [`prompts.toml`](config.md#prompts), with these facts in it: the step's prompt, its chapter's label when it has one, its check as the `check:` line words it, and `.saga/decisions.md` when that file exists.
- After a failed build `{failed}` holds the reason of that stop with its last lines under it, as many as `shown_lines` says, or `builder timed out`. The first build of a step or of a fix doesn't, also when a `when` or another check of that step failed before.
- On a fix step `{findings}` holds one `<k>. <finding>` per open finding of the review the fix answers.
- While it runs, `saga status` prints `running: build` for the step, and every command that would change its entry exits 2 with `a build of step <n> is running; wait for it to finish`, as a running check refuses.

The check alone decides:

- The builder's work comes back as its edits to the working tree, never as a verdict. Once it exits, saga runs `run` under the gate's lock, and the gate opens only when that exits 0. A builder that exits non-zero still has its check run. When that check fails too, the reason opens with `the builder failed: <line>`, the last line the builder printed, its last error when it printed nothing else, or `it printed nothing`.
- A failed check stops the run with `stop: build failed: <reason>` and counts one failure as any failed check does. `saga go` hands the step to the builder again.
- A builder that runs past [`build_limit`](config.md#rules) is stopped with its process group. The run stops with `stop: build failed: builder timed out`, counting one failure and running no check.
- A run reaching the step stops before running anything with `no write hook set: add saga.hooks.write to <path>` when the saga config names no builder or `hooks.write` holds only whitespace. It stops with `cannot read <path>: <reason>` for an unreadable config.

### Keeping one session across steps

Saga feeds the brief on standard input to both `hooks.read` and `hooks.write`. Each of these agents keeps one session when the command names it:

| Agent | Command | Its session id |
| --- | --- | --- |
| Claude Code | `claude -p --resume <session id>` | start the session once with `claude -p --session-id <uuid>`, choosing the uuid yourself, or copy the id `/status` shows in an interactive session |
| Codex, as a builder | `codex exec resume <session id> -c 'sandbox_mode="workspace-write"' -` | `codex exec` prints it in its header when the session starts; `codex exec resume --last -` resumes the newest instead |
| Codex, as a reviewer | the same with `sandbox_mode="read-only"` | the same |

In the Codex commands, `-` reads the brief from standard input.

Saga ships no builder. [Recommended setup](setup.md#the-builder) shows the via target we use, which keeps one session for each project by itself.

## The agent log

Every builder, reviewer and check run writes what it prints into one log for each saga, `.saga/agents/<saga>.log`, which the window's sidebar shows as it grows.
The log is a record for the user to read and decides nothing.

```text
check step 3: Make the tests pass
run: started 1798066787190 check round 1
tool: scripts/check test
tool+ 12 passed
run: ended 1798066789411 check passed
```

What goes in it:

- Every builder and reviewer run saga starts, a follow-up included, writes its standard output and standard error as they arrive.
- So does every check a `command_succeed` or `agent_build` step runs. A `file_exists`, `file_updated` or `file_sections` check runs no command and writes nothing to it, its `passed step <n>` line in the terminal its only record.
- The unlock id saga hands a reviewer is written as `<id>` in every place it appears, so the log never shows a key.
- Once a builder or reviewer exits, saga waits at most `OUTPUT_GRACE` for its output to reach the log before the run reads as ended. A descendant that left the run's process group and keeps its output open never holds the command, and nothing it prints later reaches the log.
- A log saga cannot create or write adds one line to stderr starting `warning: ` and changes nothing else, the run and its outcome going on as without it.

When it is emptied:

- A run of the same step as the last run, as a later review round or a follow-up, adds a blank line and its own head line after what the log holds, so every round of a step stays.
- A `command_succeed` check a run went on to after a pass is added too, so every command check of such a chain stays.
- Any other run of another step empties the log first. A saga started over or ended removes it.

### Its lines

| Line | What it says |
| --- | --- |
| `<agent> step <n>: <title>` | heads each run, `<agent>` being `builder`, `reviewer` or `check` |
| `run: started <epoch ms> <agent> round <r>` | when it started and the step's round it belongs to |
| `run: ended <epoch ms> <outcome>` | when it ended and how, after its last line |
| `tool: <run>` | the command a check runs |
| `tool+ <line>` | a line the check prints to standard output or standard error, as it arrives |
| `stderr+ <line>` | a line the builder or reviewer command prints to standard error, such as a warning of the agent's own program. A line saga reads itself, as tokens, a model or a session, keeps its form, and a line of standard output that begins so gets a space before it |
| `tool exit <code>` | the check exited non-zero |
| `saga: <text>` | a line saga adds itself |

The round comes from the state. A follow-up writes the round of the review it follows up, and a check or builder of a step with no review `round 1`.
A hook with a [name](config.md#hooks) has it written there first, as `{"model": "<name>"}`.
Without one, no line saga writes there names a model, since only the agent knows it.
An agent can [say which model it is](#the-model) itself.

A check after a builder run is no run of its own. It writes no head or `run:` lines, only its `tool:`, `tool+` and `tool exit` lines after the builder's last line and before the builder's `run: ended` line. The builder's round so holds the check that decided it, its outcome and duration staying the build's.

### Outcomes

Beside the log saga keeps the run's record, `.saga/agents/<saga>.run`, holding which process runs it, by its pid, start time and boot, when the run started and, once it ends, when it ended and its outcome. The `run: ended` line holds the same one:

| Run | Outcomes |
| --- | --- |
| a review | `approved`, `rejected`, `escalated`, `cancelled` or `interrupted`; `no verdict` when saga could not read it; `sent back` when it was sent back for its quotes or for points it left out |
| a build | `check passed`, `check failed`, `builder timed out` or `cancelled`, once the check after it decides |
| a check | `check passed`, `check failed` or `check timed out` |

### Token counts

A reviewer or builder can report what it spent, by printing one line that is a JSON object:

```json
{"tokens": {"new": 5200, "cached": 61000, "output": 900, "calls": 4}}
```

`new` and `cached` are required. `output` and `calls` may be left out by an agent that can't tell.

- A token line is one launch's cost: each run saga starts prints at most one, counting only what that run spent, never a session's running total. A round's count is the sum of its launches, and a resumed session's earlier launches are never counted again.
- `output` is the part of `new` the agent wrote, and `calls` how often the run asked its model. [`saga status --costs`](commands.md#what-the-work-costs) shows both.
- An agent that knows only its session's running total prints these two lines instead, and saga works out what the run spent:

  ```text
  session: 01a2a952 turn 3
  tokens so far in this session: 1590 new, 20512 cached, 310 output, 9 calls
  ```

  - Saga keeps the last total of each session and counts the difference, so the example adds 19 new and 11,040 cached after an earlier total of 1,571 and 9,472. The totals last past `saga end`, as the session does.
  - `turn <n>` says how many runs the session has had, this one included. On turn 1 the session has just begun, so its total counts in full. An agent that can't tell leaves `turn` out.
  - `, <n> output` and `, <n> calls` may be left out, each on its own, by an agent that can't tell. They count as 0 then.
  - A session first seen later than turn 1, or with no turn, counts nothing for its first total, since saga can't tell what was spent before. The same holds for a total lower than the last one. The next total counts on from it.
  - The session id is one word, on a line before the total. A total without one is only logged.
- Saga parses it with serde_json against one schema: `tokens` holds those four keys and no other, each a whole number of at least 0, and the object holds nothing else. Any other line, a malformed one included, is only logged.
- It adds them to the token count of the step's round under way, the round `saga status` prints. Saga keeps that in the saga's state for every run and follow-up of the round and never empties it. A check or builder run of a step with no review counts as round 1.
- `saga status --saga <name> --tokens` prints one line for each agent in each round, `<n> <round> <agent> <new> <cached> <model>`, in step order and then round order, so a passed step keeps every round's. It exits as `saga status` does.
  - `<agent>` is `reviewer` or `builder`, each counted apart. A follow-up adds to the line of the agent it follows up.
  - `<model>` is the [name of its hook](config.md#hooks), whatever the agent prints.
    Without one it is the last model the agent [named](#the-model), or `unknown` when it named none.
    Either keeps its spaces, a run of them as one.
  - A reviewer always has a line, `0 0` when it reported no tokens.
    A builder has one once it reported tokens or a model.
  - A round still running has no line until its agent reports either.
- `--tokens` takes no other flag beside `--saga`, and a bare `--tokens` exits 2 with the usage.
- The window's step list shows each round's count beside that round's `round <k>` label under the step's title, after its [reviewer](#the-model), as `<new> new, <cached> cached`. It is in the palette's faint color, one step dimmer than the label's muted color and never faded by opacity.
- Each number is written in thousands as `84k`, millions as `1.2M` past a million, or billions as `1.2B` past a billion. A round that reported none shows no count.

### The model

The simplest way to show who reviewed or built is a [name in the hook](config.md#hooks).
It counts before anything the agent prints.

Without one, a reviewer or builder can say which model it is, by printing one line that is a JSON object:

```json
{"model": "claude-fable-5-2"}
```

- It goes on a line of its own, anywhere before the answer, since saga reads the last line as the answer.
- Saga logs it as printed and keeps it for the round, since the reviewer can change between two rounds. `saga status --tokens` prints it.
- The window's step list names each round's reviewer beside its label, and the run log under each review's [result](#the-result-bar) and at its [foot](window.md#run-log).
  A builder that shares a round with a review has a row of its own above it.
  A review that named no model reads `unknown reviewer`, never left out.
- `model` is a string that isn't blank, and the object holds nothing else. Any other line is the agent's text.
- Under a hook with a name such a line is left out of the log.
- An agent such as `codex` can't tell its model and prints no such line, so give its hook a name:

  ```toml
  hooks.read = { name = "<model>", run = "via codex --read-only --model <model>" }
  ```

## How the sidebar draws a run

The window's sidebar draws the agent log, one round after another. [Run log](window.md#run-log) states the sidebar itself.

### Text

- The window shows the agent's and the tools' text exactly as printed, never rewording, joining, trimming or restyling it. The agent's text is in JetBrains Mono.
- It drops only the prefixes saga and the script add, and any terminal escape sequence or other control character but a tab, as a colored `cargo fmt --check` diff prints, which it never draws as text.
- The agent's text and saga's lines wrap as the sidebar's prose does. A command line too long for the sidebar is cut off on screen alone.
- A unified diff among the agent's lines draws as a diff, its rows unwrapped and scrolling sideways, as [Diffs](window.md#diffs) states. The agent's lines between two command bands form one run, and a diff is found within a run, so it never reaches across a command band.
- A blank line among the agent's text draws at half a line's height, so a paragraph break spaces the text without spending a whole line. Blank lines before its first line or after its last draw nothing, so the text sits as far from a band above or below it as any other.
- Consecutive rounds sit further apart than the lines within a round.

### A round's head row

- Each round starts with a row holding `ROUND <r>` in capitals, `<r>` the `round <r>` field of its head lines, then a rule running right and the round's start time at its end, from its `run: started` line, with no word before it. It shows alike while the round runs and once it ends, as `.saga/design/round-times.png` draws.
- Launches are grouped by that field rather than by counting them, so every launch of one round, a follow-up included, stays under its one row.
- It is drawn in the same Inter at the same secondary size and weight by the same header component as the list's chapter headings, as `.saga/design/shared-header-sidebar.png` draws.

### Commands and checks

- A round's commands draw as one full-width band with no gap between them: each command after a `$` with its further lines under it, and `exit <code>` in red at the right of one that failed.
- The command after `$` is colored as shell, by syntect's bundled shell syntax rather than tree-sitter, each scope mapped onto the same One Dark colors by its first part as a diff's captures are.
- Its further lines, the agent's prose, saga's lines and a check's printed lines are never colored so, and no line of the agent's text is read as code.
- A round whose `run: started` line names `check` has a head row reading `CHECK` in place of `ROUND <n>`, each round by its own kind, so a reviewer round before a check keeps `ROUND <n>`.
- A check's command band holds its command alone. The lines it printed come after, in muted text on the sidebar's own background at its edge padding, then its `Result / <outcome>` bar, green when passed and red otherwise, with its duration at the bar's right.
- A check with `output` keeps its standard output out of the terminal, while the log and the sidebar carry it.

### The result bar

- A round's `saga: ` lines draw under a bar reading `Result / <verdict>`, the verdict from the round's `run: ended` outcome, red when rejected or escalated and green when approved. The round's tokens and then its duration are at the bar's right. In a narrow run log the verdict and the duration stay whole, 16px from the tokens, whose end fades out.
- The first line under the bar of a review says who gave it, `by <model>`, or `by an unknown reviewer` when it [named none](#the-model).
- The tokens line, a line that [names a model](#the-model) and the `run:` lines are not drawn as text, and a round still running has no bar.
- A line of the round that is a JSON object with a `verdict` of `approve`, `reject` or `escalate` is never drawn as text, however many times the round printed it. A line that does not parse as such an object draws as the agent's text.

Under the bar the sidebar draws the last such line's answer, as `.saga/design/verdict-findings.png` draws, and nothing when the round has none:

| Verdict | What it draws |
| --- | --- |
| `reject` | each finding on its own: its number and `.` in red, its `at` in the text color on its own line, and its `problem` muted under it, each wrapped to the sidebar's width |
| `escalate` | its `reason` as one muted line |
| `approve` | nothing |
