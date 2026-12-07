# dancefloor

A terminal dashboard for your live Claude Code, Codex, Pi, and Antigravity sessions. It is `lazydocker` for agents.

![dancefloor dashboard](screenshots/sessions.png)

## Features

- **Finds every live session** of Claude Code, Codex, Pi, and Antigravity on this machine.
- **Shows the status** of each session: waiting for you, busy, or idle.
- **Shows context use** as a coloured bar per session.
- **Lists subagents** and opens the full thread of each one.
- **Streams the session trace**, newest first: prompts, thinking, replies, tool calls, and
  results. You can open a trace or copy its text.
- **Opens the trajectory explorer** in your browser. It shows the full run: each turn, each
  model step, the thinking behind each tool call, the results, the subagents, and the time and
  tokens of each step.
- **Writes an AI summary** of a run when you ask for it.
- **Opens the raw log** in your editor.
- **Prints a plain-text table** with `--once`, for scripts and pipes.
- **Read-only.** It reads local files. It does not change agent state. It calls a model only
  when you press `S`.

## Install

```sh
cargo install --path .
```

The binary goes to `~/.cargo/bin/dancefloor`.

## Use

```sh
dancefloor                        # the dashboard
dancefloor --once                 # one plain-text table, then exit
dancefloor --interval 5           # refresh every 5 seconds instead of 2
dancefloor --context-limit 1m     # pin the context window for every session
dancefloor --context-default 1m   # the window to assume when a session proves nothing
dancefloor explore <session-id>   # open the trajectory explorer for any session
```

- A token count can be `1m`, `200k`, or `750000`.
- All flags also accept `--flag=value`.
- `--interval` (or `-i`) takes 1 to 3600 seconds.
- `-h` shows help. `-V` shows the version.

### The `--once` table

The table has these columns: status, client, name, directory, context %, model, and uptime.
Provider errors go to stderr, so the table stays clean in a pipe.

## The session list

Each row shows:

- **Status glyph:**
  - `●?` (yellow): the session waits for you.
  - `●`: busy.
  - `○`: idle.
- **Name** of the session. This is the session title when there is one. If not, it is the
  name that the client gives, or else the directory.
- **Context bar and percent:**
  - Green: below 60%.
  - Yellow: 60% to 85%.
  - Red: 85% and above.

Press `s` to change the sort order:

- **Status:** waiting sessions first, then busy, then idle. Ties sort by name.
- **Context:** fullest first.
- **Uptime:** longest-running first.
- **Directory:** A to Z.

## Keys

### Session list and panes

| Key                     | Action                                                     |
| ----------------------- | ---------------------------------------------------------- |
| `j` `k` `↑` `↓`         | Move between sessions, or move the cursor in a focused pane |
| `enter`                 | Focus the pane, then open the trace or agent under the cursor |
| `esc`                   | Go back to the session list. From the list, quit.          |
| `/`                     | Filter the Activity pane                                   |
| `tab` `l` `→`           | Next pane                                                  |
| `shift+tab` `h` `←`     | Previous pane                                              |
| `1` to `5`              | Go to Detail, Agents, Prompt, Usage, or Activity           |
| `a`                     | Open the agent in a closed session, or focus a live session's window |
| `o`                     | Open the raw session log in your editor                    |
| `shift+O`               | Open the trajectory explorer in your browser               |
| `S`                     | Write an AI summary, then open the explorer                |
| `s`                     | Change the sort order                                      |
| `r`                     | Refresh now                                                |
| `?`                     | Help                                                       |
| `q` `ctrl+c`            | Quit                                                       |

The coloured border shows which half has the keys: the session list or the pane.

### Activity filter

| Key                     | Action                                 |
| ----------------------- | -------------------------------------- |
| any text                | Change the filter                      |
| `↑` `↓`                 | Move the cursor                        |
| `enter`                 | Keep the filter and browse the list    |
| `esc`                   | Clear the filter                       |
| `ctrl+u`                | Erase the filter text                  |

With a filter set, `esc` in the pane clears the filter first.

### Open agent thread

| Key                     | Action                       |
| ----------------------- | ---------------------------- |
| `j` `k` `↑` `↓`         | Scroll one line              |
| `space` `pgdn`          | Page down                    |
| `b` `pgup`              | Page up                      |
| `g` `home`              | Go to the top                |
| `G` `end`               | Go to the end                |
| `o`                     | Open the agent's raw log     |
| `esc` `enter` `q`       | Close the thread             |

### Open trace

| Key                     | Action                         |
| ----------------------- | ------------------------------ |
| `j` `k` `↑` `↓`         | Show the next or previous trace |
| `y`                     | Copy the full text             |
| `esc` `enter` `q`       | Close the trace                |

## Features

Under 90 columns, the session list goes above the panes.

### Main TUI Panes

1. Detail Pane: session's overview with context, status, model, and other metrics.
2. Activity Pane: prompts, tool calls, and turn-by-turn overview
3. Agents: lists agents used in session

![Activity waterfall](screenshots/activity.png)

### Trajectory and Waterfall HTML Explorer

Press `shift+O` to open the explorer for the selected session. The explorer is one HTML file in `$TMPDIR/dancefloor/`.

![Trajectory explorer overview](screenshots/explorer-overview.png)

![Trajectory explorer waterfall](screenshots/explorer-waterfall.png)

Explorer keys: `j` `k` move between steps, `[` `]` move between turns, `e` `E` go to the next
or previous failed call, `/` search, `t` open all thinking, `r` show or hide results, `x` fold
tool calls, `i` inspector, `c` copy the step, `u` go to the parent agent, `?` help.

### AI summary

Press `S` to summarize the selected session. 

`dancefloor` sends a short form of the log to `claude -p`, with no tools. The summary has the
  outcome, the findings, the decisions, the problems, and the open items.

The summary is kept in `~/.cache/dancefloor/summaries/`. The explorer tells you when the log has grown since the summary.

> `DANCEFLOOR_SUMMARY_MODEL` sets the model. The default is `sonnet`.
> `DANCEFLOOR_SUMMARIZER` sets the command to run in place of `claude`.


## Config

`dancefloor` uses `$XDG_CONFIG_HOME` when set.

```json
// ~/.config/dancefloor/config.json
{
  "default_context_limit": "1m" // Set the default context window
}
```

## Where the data comes from

`dancefloor` reads standard files written by agents. It does not call API nor writes to agents' state.

It has integrations for Claude Code, Codex, Pi, and Antigravity.

| Source | What it gives |
| ------ | ------------- |
| `~/.claude/sessions/<pid>.json` | The live session registry: pid, session id, directory, name, and status |
| `~/.claude/projects/<dir>/<session>.jsonl` | Token usage, model, title, branch, permission mode, worktree, pull request, last prompt, and activity |
| `~/.claude/projects/<dir>/<session>/subagents/` | One `meta.json` for each subagent |
| `$CODEX_HOME/sessions/YYYY/MM/DD/rollout-*.jsonl` | Codex session metadata, lifecycle, messages, reasoning summaries, tools, and token events |
| `$CODEX_HOME/session_index.jsonl` | Codex thread names |
| `$PI_CODING_AGENT_SESSION_DIR` (or `~/.pi/agent/sessions`) | Pi session headers, active-branch messages, model changes, and tools |
| `$ANTIGRAVITY_HOME` (or `~/.gemini/antigravity-cli`) | Antigravity presence locks, `history.jsonl`, `annotations/*.pbtxt`, and `brain/<id>/.system_generated/logs/transcript.jsonl` |
| `ps` | CPU and memory for each session process |
| `wl-copy`, `xclip`, `xsel`, or `pbcopy` | The first one installed, to copy a trace |

- A registry file stays after its process stops. `dancefloor` checks each entry against `ps`,
  so a crashed session goes away on the next refresh.
- The process id identifies a session, not the directory. Two sessions often run in the same
  directory.
- Codex uses `$CODEX_HOME` (default `~/.codex`).
- Pi uses `$PI_CODING_AGENT_DIR` (default `~/.pi/agent`) and `$PI_CODING_AGENT_SESSION_DIR`
  (default its `sessions` directory).
- Antigravity uses `$ANTIGRAVITY_HOME` (default `~/.gemini/antigravity-cli`).
- A missing provider directory counts as empty.
- A process with no transcript shows as a process-only row, where the client supports it.

## Develop

```sh
cargo test             # unit tests plus the render suite
cargo run -- --once
cargo install --path . # builds binary
```
