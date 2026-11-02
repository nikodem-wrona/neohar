# Workflows view: UI and UX pass

Nov 2, 2026

This plan improves the Workflows view (`packages/ui/src/workflows/`, `styles/workflows.css`) after a review of the view in use. [workflows.md](workflows.md) stays the spec of the feature. This plan changes only how the view looks and how you use it.

## Findings

| # | Finding | Where |
| --- | --- | --- |
| 1 | The cards look the same for each kind. Only a small Unicode sign (`▶ ◆ ≡`) shows the kind. "read-only" and "can edit" are grey text, but "can edit" is the risky setting | `Canvas.tsx` `ICONS`, `model.ts` `nodeLine` |
| 2 | While you edit, a card shows no part of its prompt, so you cannot see what the agent will do without opening the details | `NodeCard` |
| 3 | You add a node with a drag from a 12 px port, Tab or a right click. A hint that is always on screen explains this | `.wf-hint` |
| 4 | Tab on the canvas opens the picker and calls `preventDefault`, so the focus cannot leave the canvas with the keyboard. The cards cannot get the focus, and no key moves between them | `Canvas.tsx` `onKey` |
| 5 | **+ New**, **Duplicate** and **Delete** are a row below the list, away from the workflow that they change. Rename is a ghost button that looks like text | `WorkflowsView.tsx` |
| 6 | "This folder" next to Executions looks like a label, not a toggle. The empty state gives no next step. Undo, Redo and Close are three text buttons. The headings are all capitals | `WorkflowsView.tsx`, `workflows.css` |
| 7 | An execution looks almost the same as the editor. Only "Back to the workflow" shows the difference | `WorkflowsView.tsx`, `Canvas.tsx` |
| 8 | Fit stops at 100 %, so a small workflow fills a third of the canvas. **+ Add** opens the picker at `clientY - 300`. Edges that go into the same port are hard to select one by one | `model.ts` `fitView`, `Canvas.tsx` |

## Direction

The canvas shows a pipeline of agents. The most useful fact is the order: which nodes run at the same time, and which wait. Tidy up already puts the nodes in columns. The one strong visual change is to show these columns as stages, as faint vertical bands with a number and a name ("2 · In parallel"). During an execution, the band of the active stage is brighter. All else stays quiet: the cards keep the glass look and get a badge for "can edit files".

```
┌ neohar · main ▾ │ Review ✎                              ↶ ↷  [▶ Execute] ✕┐
├────────────────┬──────────────────────────────────────────────────────────┤
│ Workflows    + │ ░1 Start░░░░░ 2 In parallel ░░░░░░░░░ 3 Report░░░░░░░░░ │
│ ▸ Review    ⋯  │ ░░░░░░░░░░░░ ┌⬡ Code review    ┐ ░░░░░░░░░░░░░░░░░░░ │
│                │ ┌▷ Manual ──┐│ Codex  ✎ edits  │─┐ ┌☰ Review report─┐ │
│ Executions  ▾  │ │origin/main│┤ Business logic  ├─┼─┤ Claude summary  ├┄+│
│ ● #3   2m      │ └───────────┘│ Security review │─┘ └────────────────┘ │
│ ● #2   1h      │ ░░░░░░░░░░░░ └─────────────────┘ ░░░░░░░░░░░░░░░░░░░ │
│                │ [+ Add  − 100% +  Fit  Tidy up]                   [?]  │
└────────────────┴──────────────────────────────────────────────────────────┘
```

The thin-presentation rule applies. The webview does not calculate the stages. `WorkflowShown` and the graph of an execution get a `stage` for each node from the core.

## Work packages

### Step 1: UI only (done in the working tree on Nov 2, 2026)

- The keyboard: `N` opens the node picker, and Tab moves the focus as usual. Each card can get the focus (roving tabindex). The arrow keys move to the nearest card in that direction, Enter opens the details, and Delete removes the card.
- The cards: lucide icons for each kind (Play, Bot, FileText). A caution badge "Can edit" on an agent that can edit files. "read-only" is not shown, because it is the default. While you edit, an agent card shows the first line of its prompt.
- The left column: **+** next to the Workflows heading. A `⋯` menu on each row with Rename, Duplicate and Delete (Delete asks in a dialog). A select for "This folder" or "All folders". The empty state says what to do. The headings are in sentence case.
- The top bar: Undo, Redo and Close are icon buttons with tips.
- The canvas: the hint is a `?` popover with the shortcuts. **+ Add** opens the picker at the button. Fit zooms to at most 125 %.

### Step 2: add nodes where you look (done in the working tree on Nov 2, 2026)

- A dashed stub with a **+** at each output port without a connection. A click opens the picker, and the new node connects to that port.
- A small row of actions over a card on hover or focus: Edit, Execute this node, Delete.

### Step 3: stages and the execution mode (core and UI, done in the working tree on Nov 2, 2026)

- `nh-proto`: `WorkflowStage` (number, label, node ids), and `stages` in `WorkflowShown` and `WorkflowExecutionShown`. The core makes them from `graph::depths`, the same depths that Tidy up uses. A node on a loop is in no stage.
- The canvas draws a band under each column of a stage. It draws no bands when two stages overlap from left to right, because then the cards are not in columns.
- An execution gets a bar over the canvas (name, state, "Read-only", **Back to the workflow**), an amber band for the stage that works, and a slow pulse on the card of a node that works. The pulse stops with `prefers-reduced-motion`. A tint of the canvas was not necessary: the bar shows the mode.
- Later: the last line of the screen of a working agent on its card. This needs a fact from the core in `ExecutionNodeValue`.

### Not now

- Edges that go into the same port start from different points of the port. The selection of an edge is rare. Do this only if people ask for it.
