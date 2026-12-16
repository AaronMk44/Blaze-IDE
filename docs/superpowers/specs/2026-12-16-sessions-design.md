# Sessions: cost and message search (batch E)

Batch E of the owner's "build all" list (2026-12-14). This is a short design.

## Why

- **Cost.** Blaze lists every Claude session, but not what each one used. To learn whether a session was cheap or costly, the owner has to type `/cost` inside a running session. That doesn't work for a finished session.
- **Search.** The sessions search box only matches the title and the first message. "The session where we fixed the login bug" is hard to find when that came up in the tenth message.

Both answers are already in the session files Blaze reads (`~/.claude/projects/…/<id>.jsonl`). Blaze only reads them and never writes there.

## What gets built

### 1. Tokens and cost per session

**Where it shows**

| Place | What it shows |
|---|---|
| Session row in the sidebar | The cost, right-aligned on the second line, faint: `main · 2h ago            $4.10` |
| Session header (running or not) | Added to the grey line: `⎇ main · 1a2b3c4d · running · ≈ $4.10`. Hovering it shows the breakdown. |
| "This session isn't running" pane | A small usage block under the buttons (sketch below) |
| Project screen (no session picked) | `46 sessions · ≈ $212 at API prices` |

The usage block in the "isn't running" pane:

```
≈ $4.10 at API prices · 2.4M tokens
in 120k · out 80k · cache write 300k · cache read 1.9M
Opus 5.5 $3.80 · Haiku 5.5 $0.30
```

**How it's counted**

- Each of Claude's replies in the file carries a `usage` record:
  - input tokens
  - output tokens
  - cache writes (5-minute and 1-hour)
  - cache reads
  - web searches
- Claude Code writes one reply over several lines with the same message id. Blaze counts each message id once and keeps the largest numbers seen for it.
- Subagent logs (`<session id>/subagents/*.jsonl`) count toward their session.
- "Tokens" is all four kinds added together. Cache reads are usually most of them.
- A running session's cost updates as Claude works. Only the new part of the file is read each time.

**Prices**

- Built into Blaze from Anthropic's pricing page (checked 2026-12-16). There is one price row per model: input, 5-minute write, 1-hour write, cache read, output.
- The table covers every model from Opus 4 / Sonnet 4 / Haiku 4.5 to Fable 5.2, Opus 5.5, Sonnet 5.5 and Haiku 5.5.
- It follows the page's rules:
  - Haiku 5.5's higher price for prompts over 100,000 tokens
  - fast mode prices when the reply says `speed: fast`
  - the 1.1× US-only price when the reply says so
  - $10 per 1,000 web searches
- A model Blaze has no price for still counts its tokens. The cost then shows a `+` ("$4.10+"), and hovering says which model wasn't priced.

**Labelled as an estimate**

- Every cost says or hovers "at API prices". On a Claude plan (Pro, Max), tokens aren't billed one by one, so the number shows what the work would cost on the API, not what you paid.

**Format**

| Amount | Shown as |
|---|---|
| Under 1 cent | `<$0.01` |
| Under $100 | `$4.10` |
| $100 and up | `$212` |
| Tokens | `830k`, `2.4M` |

**When it's worked out**

- A background thread adds up the open project's sessions, newest first, so the rows you see fill in first.
- Other projects are added up when you open them.
- Results stay in memory while Blaze runs. A file is read again only from where Blaze stopped, unless it got smaller, in which case it is read again from the start.

### 2. Search any message

- **Same box as today.** The sidebar's search box still filters by title and first message right away.
- **When it runs:**
  - After a 0.3 s pause, once you've typed 2 or more characters, it also searches every message in the open project's sessions.
  - It runs on a background thread. A new query cancels the old one.
  - Clearing the box stops it.
- **What it searches:**
  - The prompts you typed.
  - Claude's text replies.
- **What it skips:**
  - Tool calls and tool output (file contents, command output). Find in files covers files.
  - Claude's thinking.
  - Compaction summaries.
  - Subagent logs.
- **How it matches:** the text as typed, as one phrase, ignoring case. No regular expressions.
- **Results in the sidebar:**
  - Sessions whose title matches stay in **Running** and **Earlier** as today.
  - Sessions that match only inside their messages appear in a third group, **In messages**, newest first. They join the list as they're found, so nothing above them moves.
  - Each of those rows shows its title, then a line with the first match (the match in bold), then `main · 2h ago · 3 matches`.
  - While it runs, a faint line under the list says `Searching messages… 40 of 120`.
- **Clicking a result** selects the session, as today.
  - For a session that isn't running, the pane lists its matching messages under the usage block. Each one shows `You` or `Claude`, the time, and two lines around the match, highlighted.
  - Clicking a match opens the whole message in place (up to 20,000 characters). Clicking it again closes it.
  - The pane shows up to 50 matches per session, then "and 12 more".
  - A running session shows its terminal as today. Ctrl+Shift+F finds in its scrollback.

## Not in this batch

- A full transcript viewer (reading a whole past conversation inside Blaze).
- Searching every project at once.
- Cost per day or per month, budgets and alerts.
- Showing how full the context window is.
- Saving the added-up numbers to disk between runs.
- Older `agent-*.jsonl` subagent files that sit next to sessions. Only `<id>/subagents/` is counted.

## Approaches considered

- **Tokens and cost**
  - **Reading the `usage` records in the session files, chosen.** Blaze already finds these files. It works for finished sessions, and nothing in Claude Code needs to change.
  - **Claude Code's status line or `/cost`, dropped.** The status line only covers running sessions, and Blaze would have to change the owner's Claude settings in `~/.claude`, which it never writes to.
  - **Claude Code's telemetry export (OpenTelemetry), dropped.** Blaze would have to run a collector and set environment variables. It also only sees running sessions.
- **Message search**
  - **Reading the files on each search, chosen.** It uses no extra disk or memory between searches. Each line is checked as raw text first, and only lines that might match are parsed, so most of a file is never parsed.
  - **Keeping an index, dropped.** Repeat searches would be faster, but it would keep a second copy of private chat text on disk, or use far more memory than Blaze's 80 MB goal.
  - **Running ripgrep, dropped.** It isn't installed on most Windows PCs, and raw matches would hit tool output and JSON field names.

## Costs of my calls

- **A forked session counts the history it copied from its parent.** Both sessions show that spend, and the project total counts it twice. Telling copied messages apart isn't possible from one file.
- **The first add-up of a big project reads every session file once per Blaze run.** For a few GB this is some seconds of background disk reading. The rows fill in as it goes.
- **Each message search reads the project's session files again.** On a few GB it can take a few seconds. Progress shows, and the next query cancels it.
- **Built-in prices go stale when Anthropic changes them.** They need a Blaze update. A newer model with no price shows the `+`.

## Left to the builder

- Where the usage counting lives: `blaze-sessions`, or Blaze's workers.
- How usage results and search results stream to the UI.
- How model ids map to price rows (dates on the end, `<synthetic>` replies).
- How rows look in both themes.
- Tests, using made-up session files:
  - one message id over several lines counts once
  - cache write 5-minute and 1-hour prices
  - Haiku 5.5's 100,000-token tier
  - fast mode
  - an unknown model gives a `+`
  - subagent logs are added
  - only the new part of a growing file is read
  - a file that got smaller is read again
  - the cost formats
  - search finds a prompt and a reply but not tool output or thinking
  - a match across a JSON escape (a quote or a newline in the message)
  - case is ignored
  - a new query cancels the old one
  - the **In messages** group
  - the matches list in the pane and the 50 cap
