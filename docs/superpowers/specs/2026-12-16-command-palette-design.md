# Command palette (batch F)

Batch F of the owner's "build all" list (2026-12-14). This is a short design.

## Why

Blaze's actions are spread out. Some are on shortcuts, some on buttons, and some only on
right-click menus. A few, like Git Push or the theme, are only on buttons. You have to know
where each one lives. The palette puts every action in one box: press Ctrl+Shift+P, type a
few letters, press Enter. Each row also shows its shortcut, so the palette teaches the keys.

## What gets built

### 1. One box for commands and files, as in VS Code

- **Ctrl+Shift+P** opens the box with `>` already typed, and lists commands. It works
  everywhere, even while Claude's terminal or a shell has the keyboard, and in SSH mode too.
- **Ctrl+P** still opens the same box without `>`, and lists files, as today.
- Deleting the `>` switches to files. Typing `>` first switches to commands.
- With no project picked, or in SSH mode, there are no files to list. Deleting the `>` then
  shows "Pick a project to find its files."
- While the box is open, Ctrl+P and Ctrl+Shift+P switch between the two lists. Pressing the
  key of the list already showing closes the box.
- The box looks and works like today's Ctrl+P box: the same place, ↑ ↓ to move, Enter to run,
  Esc or a click outside to close. Letters you typed show in bold in each row.

```
┌────────────────────────────────────────────────────────────┐
│ >git p                                                     │
├────────────────────────────────────────────────────────────┤
│ Git: Pull                                                  │  ← selected
│ Git: Push                                                  │
│ Go to project: payments-api                    Ctrl+2      │
└────────────────────────────────────────────────────────────┘
```

**A change to today's keys.** Today, Ctrl+Shift+P from a terminal opens the file box. After
this batch it opens commands. Files are one key away: Backspace (to delete the `>`) or Ctrl+P.
"Go to file" is also the first command.

### 2. What the palette lists

Commands are grouped by a word at the front, so typing `git` lists the Git commands.

| Group | Commands |
|---|---|
| Sessions | New session · Session: Fork · Session: Copy ID · Session: Find in output · Next running session · Previous running session |
| Go to | Go to file… · Go to project: *each project* · Go to session: *each running session, in every project* (with "needs you" when it waits on you) |
| Project | Project: Add… · Project: Rename · Project: Reveal folder |
| File (the code tab in front) | File: Add to Claude · File: Open in editor · File: Reveal in Explorer (Finder on macOS) · File: Copy path · File: Find in file · File: Close tab |
| Files panel | Find in files · Show or hide files panel |
| Terminal | Show or hide terminal panel · Terminal: New terminal |
| Git | Git: Show changes · Git: Show history · Git: Show branches · Git: Pull · Git: Push · Git: Sync |
| View | Theme: System · Theme: Light · Theme: Dark · Switch to SSH mode (or Switch to Code mode) |
| SSH | Connect to server: *each server* · Server: Add… · Run snippet: *each snippet* · Snippet: Add… |

**Rules for the list**

- **Only what can run now is listed.** For example:
  - With no code tab in front, the File commands are hidden.
  - With no session on screen, the Session commands are hidden.
  - In a project that isn't a git repository, the Git commands are hidden.
  - Run snippet lists only the snippets that work for the shown server, and only while it is
    connected.
- **Nothing that ends or deletes anything.** Stop session, Discard, Disconnect and the Remove
  items stay in their right-click menus, where they are today. A stray Enter in the palette
  must never end Claude's work or lose files.
- **Connect to server** works from Code mode too. It switches to SSH mode and connects.
- **Git Pull, Push and Sync** do what the Git tab's buttons do. They open the Git tab, so you
  can see the result.
- **Shortcuts on the right.** Each row shows the form that works even while a terminal has the
  keyboard, such as Ctrl+Shift+N rather than Ctrl+N. On macOS, rows show Cmd.

**Order**

- With nothing typed after `>`, commands you ran recently come first (up to 5, newest first),
  then the rest in the table's order.
- Blaze only remembers recent commands while it runs. They aren't saved.
- Once you type, rows are ranked the same way Ctrl+P ranks files.

### 3. After a command runs

- The box closes and the command runs, the same as its button or shortcut.
- The keyboard goes back to where it was before the box opened: Claude's terminal or the shell.
  The exception is a command that opens its own box or form (Add project, Rename, Find in
  files, Find in file, Find in output, Add server, Add snippet), which takes the keyboard
  instead.

## Not in this batch

- Changing shortcuts, or giving a command a new one.
- More VS Code modes: `:` to go to a line, `@` for symbols.
- Searching sessions that aren't running from the palette. The sidebar's search box does that,
  message search included.
- Saving recent commands between runs.
- Commands that end or delete things (see above).

## Approaches considered

- **One box for files and commands, as in VS Code: chosen.** It reuses the Ctrl+P box, its
  ranking and its keys. The owner already knows it from VS Code.
- **A second, separate box for commands: dropped.** It would be two nearly identical boxes.
  From a terminal, Ctrl+Shift+P could still only mean one of them.
- **A menu bar (File, View, Git…): dropped.** It needs the mouse and has no search. It also
  takes space at the top of the window.

## Left to the builder

- How the command list is built (for example, one function that looks at what is on screen
  and returns the rows that can run, each row carrying the actions it runs).
- Row height, colours and the hint text, as long as they match the Ctrl+P box in both themes.
- Tests: the list for each situation above, the `>` switch, the key swaps, recent order,
  focus going back, and that no command ends or deletes anything.
