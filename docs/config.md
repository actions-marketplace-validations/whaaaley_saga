# Configuration

Saga's config holds the commands saga calls, its hooks, and your settings.
This page has one to start from, then every setting, and how a project gets its own.

```toml
[saga]
hooks.read = "via claude --read-only"
```

That one line, in `~/.config/saga/config.toml`, is enough for most projects.

## Recommended config

This config has a reviewer and a builder for every project, each a [via](https://github.com/whaaaley/via) target:

```toml
[saga]
hooks.read = { name = "Claude", run = "via claude --read-only" }
hooks.write = { name = "Codex", run = "via codex --write" }
```

The names are what the window shows beside each review and build.

The window plays its sounds through the program you name. Pick the line for yours:

```toml
[saga-window]
sound_command = ["paplay"]                  # PulseAudio or PipeWire
sound_command = ["pw-play", "-"]            # PipeWire alone
sound_command = ["aplay", "-q"]             # ALSA
sound_command = ["afplay"]                  # a Mac, and the default there
sound_command = []                          # no sounds
```

## Every setting

These are all there are:

| Setting | At first | What it decides |
| --- | --- | --- |
| `saga.hooks.read` | none | the command that [reviews](gates.md#naming-the-reviewer) |
| `saga.hooks.write` | none | the command that [builds](gates.md#agent-builder-gates). Without one the working agent writes those steps itself |
| `saga.hooks.issues` | none | the command that lists the project's [issues](commands.md#saga-issues) |
| `saga.hooks.remind` | none | the command that is told when [nothing moves](commands.md#saga-remind) |
| `saga.approve_for_me` | `false` | whether the reviewer answers a `user_review` step [before you do](gates.md#approve-for-me) |
| `saga.round_cap` | `10` | how many failures a step may have before it is [stuck](commands.md#the-round-cap) |
| `saga.remind_after` | `60` | after how many minutes without movement `hooks.remind` runs |
| `saga.rules.check_limit` | `"30m"` | when a check is stopped, and with it the check of a `when` |
| `saga.rules.agent_limit` | `"1h"` | when a reviewer or a builder is stopped |
| `saga.rules.script_limit` | `"30s"` | when `hooks.issues` or `hooks.remind` is stopped |
| `saga.rules.wait_limit` | `"12h"` | when `saga go --session` stops waiting for you. Your answer still counts later, and wakes nobody unless a saga of that project still waits for a time |
| `saga.rules.idle_after` | `"15m"` | when an agent that did nothing counts as idle, as the `worked` of [`saga status --json`](commands.md#who-works-on-a-saga) says |
| `saga.rules.shown_lines` | `40` | how many of a failed check's last lines the agent or the builder gets |
| `saga.rules.asks_for_verdict` | `1` | how often one review is sent back for an answer saga can read |
| `saga.rules.asks_for_quotes` | `1` | how often it is sent back for quoted lines that aren't in the file |
| `saga.rules.asks_for_points` | `5` | how often it is sent back for points it left out |
| `saga.rules.doubtful_findings` | `"drop"` | whether a `doubtful` finding goes to the agent, `send`, or stays in the log, `drop` |
| `saga.rules.unproven_findings` | `"drop"` | the same for one whose quoted lines aren't in the file, once saga has asked for them |
| `saga.rules.low_harm_findings` | `"send"` | the same for one of `low` harm |
| `saga.rules.empty_rejection` | `"pass"` | what a rejection comes to when all its findings were dropped: the step passes, `pass`, or it counts as a reviewer that escalates, `ask` |
| `saga-window.sound_command` | `["paplay"]`, on a Mac `["afplay"]` | the program that plays the window's [sounds](window.md#sounds) |

[Hooks](#hooks) and [Rules](#rules) state what each takes.
The window accepts nothing for you: only a `user_review` step asks. You answer it, or your reviewer does once you set `approve_for_me`.

## Where saga finds its config

All settings stand in one file of yours, `$XDG_CONFIG_HOME/saga/config.toml`, or `$HOME/.config/saga/config.toml` when that variable is unset.
A project has a block of its own there, for whatever differs in it:

```toml
[saga]
hooks.read = "via claude --read-only"
round_cap = 5

[saga-window]
sound_command = ["pw-play", "-"]

[project."~/work/tooling/canon".saga]
hooks.read = "via claude --read-only --model <other model>"

[project."~/work/clients/**".saga]
round_cap = 3
```

- `<path>` in `[project."<path>".saga]` is an absolute path or one starting `~/`, which names your home. It matches the project folder it names, or, ending `/**`, every project inside that folder.
- Each setting counts from the most specific block that sets it: an exact path before a `/**` one, a longer path before a shorter, and `[saga]` last. So a project setting only `round_cap` still runs the reviewer `[saga]` names.
- Hooks and rules are taken one by one. A block setting only `hooks.write` changes no other hook, and a blank one, `hooks.write = ""`, turns it off there.
- A project holds no settings: with a `.saga/config.toml` every command that reads the config exits 2 with `cannot read .saga/config.toml: settings stand in <path> alone, this project's under [project."<project>".saga]`. So no file an agent works beside changes them.
- A change applies at the next command, needing no Accept. The `inputs` of [`saga status --json`](commands.md#--json) hold the file, whether or not it exists, so the window watches it.
- After its `state:` line, `saga start` prints `config: <path>` when there is one, and one `found: <path>` line per saga or chapter file read from the global folder, so the run shows where its settings came from.
- Saga writes to it only in `saga init`: the reviewer you give it when none is set, and each [rule](#rules), `round_cap` and `remind_after` it has no value for. It changes no value that is there. `saga init` also writes [`prompts.toml`](#prompts), once.
- The window's saved tabs sit beside it in `tabs.toml`, as [What it remembers](window.md#what-it-remembers) states, so `config.toml` holds only settings.

### Where a command's script is looked for

- A hook's command runs through `sh -c` in the project folder.
- A script that stands in the config's own folder runs from there, also in a project's block. It is the command's first word, or the word right after a shell or interpreter. With options between them, give its whole path, as `bash -e ~/.config/saga/scripts/issues.sh`. So `sh scripts/issues.sh` runs `~/.config/saga/scripts/issues.sh` in every project, with no copy in any tree.
- Everything else stays as it is, so a script that isn't there is looked for in the project, and code, as after `sh -c`, runs as written with what follows it.
- A command named without a `/`, such as `via`, is looked up on `PATH`, as in any shell.

### Where a saga or chapter is looked for

- `saga start <name>` looks in the project's `sagas/` and `.saga/sagas/`, then in `$XDG_CONFIG_HOME/saga/sagas/`.
- An include looks for a chapter first, in the project's `chapters/` and `.saga/chapters/`, then in `$XDG_CONFIG_HOME/saga/chapters/`. When there is none, it looks for a saga as `saga start` does.
- The same name in both of the project's folders exits 2. The same name in the project and the global folder does not: the project's counts.
- A name found nowhere exits 2 naming every folder it looked in, as [`saga start`](commands.md#saga-start) states.

### When the file is wrong

Each of these exits 2 at any command reading the config:

| What is wrong | It prints |
| --- | --- |
| the file is not valid TOML | `cannot read <path>: <reason>` |
| a key of `[saga]` that is no setting | `cannot read <path>: saga.<key> is not a saga setting` |
| `round_cap` or `remind_after` is no such number | `cannot read <path>: saga.<key> is not a whole number of at least 1` |
| `approve_for_me` is anything else | `cannot read <path>: saga.approve_for_me takes true or false` |
| a `project` key is not a table, or its path is neither absolute nor starts `~/` | `cannot read <path>: project.<key> is not an absolute or ~/ path` |
| a project's block holds anything but `saga` | `cannot read <path>: project.<key> holds <other>, and takes only saga` |
| a key of `[saga-window]` other than `sound_command` | `cannot read <path>: saga-window.<key> is not a saga-window setting` |
| `saga-window` is not a table | `cannot read <path>: saga-window is not a table` |

A mistake in another project's block counts too, so it shows before that project runs.
With neither `XDG_CONFIG_HOME` nor `HOME` set there is no config, and these commands exit 2 with `no folder for config.toml: set XDG_CONFIG_HOME or HOME`.

## Hooks

A hook is a named point at which saga runs one project command from the saga config, as git and Claude Code hooks are:

```toml
[saga.hooks]
read = "via claude --read-only"
write = "via codex --write"
issues = "sh scripts/issues.sh"
remind = "sh scripts/remind.sh"
```

| Hook | When saga runs it | It reads | It answers with |
| --- | --- | --- | --- |
| `read` | an agent review gate | the brief on standard input | [its verdict line](gates.md#the-answer) |
| `write` | an agent builder gate | its brief on standard input | its edits to the working tree |
| `issues` | [`saga issues`](commands.md#saga-issues) | nothing | one issue per line |
| `remind` | [`saga remind`](commands.md#saga-remind), once nothing has moved for `remind_after` minutes | the reminder on standard input | nothing saga reads |

- `read` may read files and answers.
  `write` may read and change them, and a command then checks the edits.
- Each hook is one command. The agent, the model and the effort are in it, and saga hands it over without reading it, so every reviewer and builder is treated alike.
- `read` and `write` also take a table with a `name`, as `read = { name = "Claude", run = "via claude --read-only" }`.
  The name stands wherever saga or the window says who reviewed or built, and counts before a [model the agent names](gates.md#the-model).
  A plain command replaces a table whole, its name included.
- A table with no `run` exits 2 with `cannot read <path>: saga.hooks.<key> has no run`.
  A blank `name` exits 2 with `cannot read <path>: saga.hooks.<key> has a name that is not a nonempty string`.
  The name `unknown` stands for no name, so it exits 2 with `cannot read <path>: saga.hooks.<key> has the name unknown, which stands for no name`.
  Any other key exits 2 with `cannot read <path>: saga.hooks.<key> holds <other>, and takes only name and run`.
- A hook set to anything else, a list included, exits 2 with `cannot read <path>: saga.hooks.<key> is not a command`.
- A check's `run` is not a hook. Saga runs it as a step's check and judges it by its exit status.
- `saga.hooks` that is not a table exits 2 at any command reading the saga config with `cannot read <path>: saga.hooks is not a table`, and a key in it other than these four with `cannot read <path>: saga.hooks.<key> is not a hook`.
- `agents`, `agent_review`, `agent_build` and `issues` directly in `[saga]` are no saga setting, refused as any unknown key is.

## Rules

What saga waits for, how often it asks again and what it does with a finding stands in `[saga.rules]`. `saga init` writes it, with the values of [the table](#every-setting).

- A time is a whole number and `s`, `m` or `h`, as `"90s"`, and at least one second. `shown_lines` is a whole number of at least 1, and an `asks_for` one of at least 0.
- Saga keeps no value to fall back on. With a rule missing, `saga start`, `saga go`, `saga issues` and `saga remind` start nothing and exit 2 with `<path> has no saga.rules.<rule>: run saga init, which adds it`.
- Every other command goes on without it. `saga status` shows the saga as always, and `saga status --json` names the rule in its `error`.
- Any other value exits 2 at any command reading the config with `cannot read <path>: saga.rules.<rule> is not <what it takes>`:

| Rule | What it takes |
| --- | --- |
| the ones that hold a time | `a time such as "30m"` |
| `shown_lines` | `a whole number of at least 1` |
| `asks_for_verdict`, `asks_for_quotes`, `asks_for_points` | `a whole number of at least 0` |
| `doubtful_findings`, `unproven_findings`, `low_harm_findings` | `drop or send` |
| `empty_rejection` | `pass or ask` |

- A rule saga doesn't know exits 2 with `cannot read <path>: saga.rules.<rule> is not a rule`, and `rules` that is no table with `cannot read <path>: saga.rules is not a table`.

## Prompts

Every word saga sends an agent stands in one file, `prompts.toml` beside the global `config.toml`. `saga init` writes it once, and from then on it is yours: saga adds nothing to it, never changes it and keeps no copy to fall back on.

```toml
[reviewer]
brief = '''
Review step {step} of the saga {saga} in {project}: {prompt}

Settled decisions the work follows:
{decisions}

End your reply with one JSON line: {"verdict": "approve", "id": "{id}"} when nothing is wrong
'''
```

- A name in braces is a place, which saga fills with a fact.
- Blank lines divide a text into paragraphs. A paragraph with a place saga has nothing for is left out with the blank lines after it, such as the decisions of a project that has none.
- A paragraph with `{id}` always stays, since saga could not read an answer without the id. A place with nothing to say is empty there.
- Saga does nothing else to a text, so all other blank lines and spaces reach the agent. A fact goes in as it is, once, without the line end after it: braces and blank lines in a step's prompt stay what they are.
- The texts of `agent.user_rejected.no_reason` and `agent.lint` end a line saga prints, so one over several lines is put on one.

| Entry | Who reads it, and when | Its places |
| --- | --- | --- |
| `reviewer.brief` | the reviewer, as each review starts | `{step}`, `{saga}`, `{project}`, `{prompt}`, `{changes}`, `{for_the_user}`, `{points}`, `{decisions}`, `{last_findings}`, `{id}` |
| `reviewer.for_the_user` | goes into `{for_the_user}` on a `user_review` step, with `approve_for_me` set | none |
| `reviewer.no_verdict` | the reviewer, when saga could not read its reply | `{brief}` |
| `reviewer.quote_not_found` | the reviewer, when quoted lines are not in the file | `{findings}`, `{brief}` |
| `reviewer.points_missing` | the reviewer, when it left points without an answer | `{missing}`, `{brief}` |
| `builder.brief` | the builder, as each build starts | `{step}`, `{saga}`, `{prompt}`, `{chapter}`, `{check}`, `{failed}`, `{decisions}`, `{findings}` |
| `agent.rule`, and `hint` and `next` in `agent.<stop>` | the working agent, under what a command prints, as [The hint block](commands.md#the-hint-block) states | `{go}`, `{name}` |
| `agent.user_rejected.no_reason` | the working agent, after `the user gave no reason`, when the window's Reject was pressed | none |
| `agent.lint.file_exists` and `agent.lint.freshness` | whoever runs [`saga lint`](commands.md#saga-lint), after what the warning found | `{path}` |
| `agent.lint.line_count` | the same | none |
| `agent.lint.uncommitted` | the same | `{question}`, the step that asks the user |
| `agent.reminder.text` | `hooks.remind` | `{saga}`, `{minutes}`, `{status}` |
| `agent.reminder.paused` | an agent that works while its saga is paused, by [`saga remind --session`](commands.md#an-agent-that-works-while-its-saga-is-paused) | `{saga}`, `{step}`, `{since}` |

`{changes}` holds the [changes files](gates.md#the-changes-file), or `the working tree` in a project without a repository. `{brief}` is the whole brief again. `{last_findings}` lists what the last review of this step found, and is empty in the first one and after one that ended without an answer. The brief `saga init` writes doesn't use it: a reviewer whose command starts a new conversation each time knows them only from there.

### When the wording is missing

A review or build whose text saga can't find or use never starts. The command exits 2, the step stays where it is, no failure is counted and nobody is asked. Once the file is right, `saga go` goes on.

| What is wrong | It prints |
| --- | --- |
| there is no file | `no <path>: run saga init, which writes it` |
| an entry is missing | `<path> has no <entry>` |
| the file is not valid TOML | `cannot read <path>: <reason>` |
| saga knows no such entry | `cannot read <path>: <entry> is not an entry saga knows` |
| an entry is not a text | `cannot read <path>: <entry> is not a text` |
| a text names a place its entry doesn't have | `cannot read <path>: <entry> uses {<name>}, and takes <names>` |
| `reviewer.brief` has no `{id}` | `<path>: reviewer.brief has no {id}, so saga could not read the reviewer's answer` |

The lines under a stop start nobody, so a command goes on without them and prints that reason as its `hint:` line.
