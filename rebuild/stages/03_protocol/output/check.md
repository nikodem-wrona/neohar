pass

Walk-through by Claude on 2026-12-15, with `protocol.md` only. Each step names the message and its section.

1. The iPhone app sends `tasks.create {node: "win", project: "game", harness: "claude"}` (11). The server stores an outbox row and sends `SendMessage` with the `neohar.*` task keys and no push config (4, 8).
2. `win` checks project, harness and profile against its card (4), answers with the `Task` in `SUBMITTED`, and pushes `statusUpdate` `SUBMITTED` (`seq` 41) and `WORKING` (`seq` 42) to `/push/win` (8). The server applies them in order and sends `changed` to the apps (11).
3. The agent calls `ask_question` (9). `win` pushes `statusUpdate` `INPUT_REQUIRED` with `neohar.reason: question` and the `questionId` (6), `seq` 43. The server sends APNs to the iPhone and the Mac (11).
4. The iPhone sends `tasks.answer` (11). The server sends `SendMessage` with `taskId`, `neohar.questionId` and a new `messageId` (6). `win` stores the answer, resumes the session (`--resume`, 10) and pushes `WORKING` (`seq` 44). The answer's delivery becomes `delivered`.
5. The agent calls `delegate_task {node: "pi", project: "tools"}` (9). `win` sends `SendMessage` to `pi` with `neohar.parentTaskId`, `neohar.depth: 1`, and its own `/push` as push config (4), using its `[peers]` token (2). `win` pushes the parent's `INPUT_REQUIRED` with `neohar.reason: waiting_for_child` (`seq` 45). The agent ends its turn.
6. `win` goes to sleep. The server's liveness check fails three times and marks `win` offline (8).
7. `pi` runs the child, pushes its events to `/push/pi` (8), and ends in `COMPLETED` with the `result` artifact (4). Its best-effort post to `win`'s `/push` fails and is not retried (9, path 1).
8. The server's replica shows the child final and the parent waiting for it, so it puts `SendMessage` with `neohar.kind: child_result` in the outbox for `win` (9, path 2).
9. `win` wakes. The next liveness check succeeds; the server calls `neohar/GetEvents {afterSeq: 45}` (nothing new) and flushes the outbox (8). `win` resumes the parent with the child's result (9) and pushes `WORKING` (`seq` 46).
10. The parent ends: `win` pushes the `result` artifact and `COMPLETED` (`seq` 47, 48) (4, 8). The server sends APNs for the ended task (11).

End state of the server's replica: the `win` task `COMPLETED` with its result, the `pi` child `COMPLETED` with its result and the parent link, the answer `delivered`, the outbox empty, `last_seq` of `win` = 48. Correct.

Gap found and fixed in this pass: step 7 had no sure path when the parent's node was asleep; section 9 now has the server's `child_result` message.
