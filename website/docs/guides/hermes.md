---
title: Hermes Agent
description: "Chat with Hermes Agent of Nous Research in the Hermes view: set up Hermes, start a chat in a folder, answer approvals, and what happens when the app quits."
sidebar_position: 5.5
---

[Hermes Agent](https://hermes-agent.nousresearch.com/docs) is an agent of Nous Research. neohar
shows it in a chat, not in a terminal pane. The core runs `hermes acp` and speaks the Agent Client
Protocol (ACP) to it. The gateway of Hermes owns each session, so a turn continues when the app
quits. When the app starts again, the core resumes the sessions and the chats come back.

## Set up Hermes

Do these steps one time, in a terminal:

1. Install Hermes Agent with the installer of its docs.
2. Set a model provider with `hermes model`. For a ChatGPT or Codex subscription, use
   `hermes auth add openai-codex`.
3. Run `hermes acp --check`. It must say `Hermes ACP check OK`.

`hermes.command` and `hermes.args` in the config of neohar give the program. The defaults are
`hermes` and `acp`. The core finds the program with the `PATH` of your login shell.

## Chat

Press `⌘⇧H`, or click **Hermes** in the status bar, to open the Hermes view. Do the same to close
it. The view takes the middle of the window, as the Git view does, and the panes continue to
run. The phone app has no Hermes view.

- The pen button at the top of the left column starts a new chat. Hermes works in the folder of
  the window. Type the first prompt, and the chat starts.
- The left column lists the open chats by folder. A chat that is not idle shows its state in the
  codes of the board: **WORK** (green), **WAIT** (amber, an approval waits), **ERR** (red,
  disconnected) or **INIT** (starting). The × button of a row closes the chat. The session stays
  in Hermes. Right-click a row for its menu: **Close chat** does the same as the × button.
  **Delete chat…** asks first, then closes the chat and deletes its session in Hermes
  (`hermes sessions delete`). You cannot open a deleted session again.
- Enter sends the prompt. Shift+Enter makes a new line. A prompt during a turn waits above the
  field, under **Next**, until the turn ends. The pencil button puts it back in the field, and the
  × button removes it.
- To send images with a prompt, click the image button under the field, or paste an image in the
  field (for example a screenshot with ⌘V). Hermes accepts PNG, JPEG, GIF and WebP images, at most
  10 images of 10 MiB each in one prompt. The images show above the text until the prompt goes.
  Click an image of a sent prompt to see it in full size. After a restart of neohar, the chat shows
  only the text of old prompts, because Hermes gives back only the text. On the command line, use
  `nh hermes prompt <chat> [text] --image <path>`.
- The square button, or Escape in an empty field, stops the turn. While a turn works, the field
  shows how long it works.
- The model and the mode are under the field. **Default** asks before each edit; **Accept Edits**
  and **Don't Ask** allow more. The ring shows how much of the context window the chat uses.
- The steps of Hermes (thoughts and tool calls) fold into one line, for example "Read 3 files, ran
  1 command". The line is open while a step runs. Click it to open or close it. A line under the
  turn tells how long the turn worked.
- When the edits of the chat changed files, a line above the field lists them with the lines that
  they added and removed. **Review in Git** opens the Git view of the folder.
- The copy button under an answer copies its text. The **…** menu of the chat copies the session id
  of Hermes and closes the chat.

## Approvals

An approval of Hermes shows above the field, with the options that Hermes gives and the time that
is left. Click an option, or focus the card and press its number. A file edit asks in the mode
**Default**. A shell command asks only when `approvals.mode` of Hermes is `manual`. The shield
button under the field shows the mode and what it means.

When no window of neohar has the focus, an approval and the end of a turn show a notification. The
setting `agents.turn_end_notice` turns off the notification of the end of a turn.

Hermes denies an approval that nobody answers after `approvals.timeout` of Hermes, also when neohar
is closed. The default is 300 seconds. Set `hermes.approval_timeout_s` of neohar to the same value,
so that the card shows the right state.

## Limits

- A turn that Hermes continued while the app was closed shows **Working?** and no time: ACP tells the end of a
  turn only to the client that sent the prompt, so neohar guesses it.
- neohar shows only the chats that it started. A session of the Hermes TUI is not in the list.
- Hermes has no question tool in ACP, so it cannot ask a question in the chat.
