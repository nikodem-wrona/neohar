// The canvas of a workflow, as in n8n: a card for each node and a curve for each connection. The
// person pans with a drag of the empty canvas or with two fingers, zooms with a pinch or the mod
// key and the wheel, drags a card to move it, and drags from the output port of a card to a card
// to connect them. A drag from a port to an empty place opens the node picker there.
//
// The cards are HTML in one layer that the pan and the zoom move and scale, so the text stays
// sharp. The connections are SVG paths in the same layer, under the cards. The page keeps only the
// drag in progress: a move or a connection goes to the core as a save of the graph, and the canvas
// draws the graph that the core gives back. An execution shows its graph read-only, with the state
// of each node.

import type {
  ExecutionNodeValue,
  ExecutionValue,
  WorkflowGraph,
  WorkflowNode,
  WorkflowProblem,
  WorkflowStage,
} from '@neohar/transport';
import { Bot, CircleHelp, FileText, Minus, Pencil, Play, Plus, Trash2 } from 'lucide-react';
import {
  type ComponentProps,
  type KeyboardEvent,
  memo,
  type PointerEvent,
  type ReactElement,
  type SyntheticEvent,
  useCallback,
  useEffect,
  useRef,
  useState,
} from 'react';
import { isDrag } from '../app/drag';
import { useLayer } from '../app/layer';
import { Button } from '../components/ui/button';
import {
  ContextMenu,
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuSeparator,
  ContextMenuShortcut,
  ContextMenuTrigger,
} from '../components/ui/context-menu';
import { Kbd } from '../components/ui/kbd';
import { Popover, PopoverContent, PopoverTrigger } from '../components/ui/popover';
import { Tip } from '../shell/Tip';
import { useLatest, useSelect, useValue } from '../lib/hooks';
import { cn } from '../lib/utils';
import { createValue } from '../lib/value';
import {
  edgeMiddle,
  edgePath,
  edges,
  fitView,
  HOME,
  NODE_H,
  NODE_W,
  nodeAt,
  nodeLine,
  nodeTitle,
  type Direction,
  isActive,
  nodeToward,
  stageBands,
  openOutputs,
  stubOf,
  type Point,
  portIn,
  promptLine,
  portOut,
  problemsOf,
  runLine,
  tone,
  toCanvas,
  type View,
  zoomAt,
} from './model';

export interface CanvasProps {
  graph: WorkflowGraph;
  /** The workflow or the execution that the canvas shows. A new one fits the view. */
  fitKey: string;
  problems: readonly WorkflowProblem[];
  /** The stages of the graph, from the core. The canvas draws a band under each column. */
  stages: readonly WorkflowStage[];
  /** The execution that the canvas shows. Without it, the canvas edits the graph. */
  execution?: ExecutionValue | undefined;
  base?: string | null | undefined;
  selected: string | null;
  onSelect(node: string | null): void;
  onOpen(node: string): void;
  onMove(node: string, at: Point): void;
  onConnect(from: string, to: string): void;
  onDisconnect(from: string, to: string): void;
  onDelete(node: string): void;
  /** Executes only this node, with the reports of the last execution as its inputs. */
  onExecuteNode(node: string): void;
  /** Opens the node picker at a screen point, for a node at a canvas point. */
  onPick(screen: Point, at: Point, from?: string): void;
  onTidy(): void;
}

type Drag =
  | { kind: 'pan'; pointer: number; start: Point; origin: View; moved: boolean }
  | { kind: 'node'; pointer: number; id: string; start: Point; origin: Point; moved: boolean }
  | { kind: 'wire'; pointer: number; from: string; to: Point };

const ICONS: Record<WorkflowNode['kind'], typeof Bot> = {
  manual: Play,
  agent: Bot,
  report: FileText,
};

const ARROWS: Record<string, Direction> = {
  ArrowLeft: 'left',
  ArrowRight: 'right',
  ArrowUp: 'up',
  ArrowDown: 'down',
};

/** The keys of the canvas, for the help popover. */
const KEYS: readonly (readonly [string, string])[] = [
  ['Drag a port', 'Connect, or add a node there'],
  ['N', 'Add a node'],
  ['← ↑ → ↓', 'Go to the next card'],
  ['Enter', 'Edit the selected card'],
  ['Delete', 'Remove the selected card or connection'],
  ['⌘Z  ⌘⇧Z', 'Undo, redo'],
  ['⌘0', 'Fit the workflow'],
  ['Esc', 'Clear the selection, then close'],
];

function capture(area: HTMLElement | null, event: { pointerId: number }): void {
  try {
    area?.setPointerCapture(event.pointerId);
  } catch {
    // A pointer that ended already has no capture.
  }
}

/** A button that shows only a sign. Its name is its label, and a tooltip shows it. */
function SignButton({ tip, ...rest }: { tip: string } & ComponentProps<'button'>) {
  return (
    <Tip text={tip}>
      <button type="button" aria-label={tip} {...rest} />
    </Tip>
  );
}

/** A button of the toolbar of the canvas. */
function ToolButton(props: ComponentProps<typeof Button>) {
  return <Button variant="ghost" size="xs" className="px-2 text-muted-foreground" {...props} />;
}

/** The card of a node. It renders again only when its node, its state or its problem changes. */
const NodeCard = memo(function NodeCard(props: {
  node: WorkflowNode;
  run: ExecutionNodeValue | undefined;
  /** The first problem of the node, while the canvas edits the graph. */
  issue: WorkflowProblem | undefined;
  selected: boolean;
  /** The card that Tab goes to: the selected card, else the first card. */
  tabStop: boolean;
  editing: boolean;
  base: string | null | undefined;
  onNodeDown: (event: PointerEvent, node: WorkflowNode) => void;
  onPortDown: (event: PointerEvent, node: WorkflowNode) => void;
  onEdit: (node: string) => void;
  onRemove: (node: string) => void;
  onExecute: (node: string) => void;
}) {
  const { node, run, issue } = props;
  const state = run ? tone(run.state) : null;
  const Icon = ICONS[node.kind];
  const note = props.editing ? promptLine(node) : '';
  const card = (
    <div
      className={cn('wf-node glass', {
        selected: props.selected,
        problem: props.editing && issue !== undefined,
        [`tone-${state ?? 'none'}`]: true,
        working: run?.state === 'working',
        trigger: node.kind === 'manual',
      })}
      style={{
        left: `${node.x}px`,
        top: `${node.y}px`,
        width: `${NODE_W}px`,
        height: `${NODE_H}px`,
      }}
      data-node={node.id}
      tabIndex={props.tabStop ? 0 : -1}
      role="group"
      aria-label={nodeTitle(node)}
      onPointerDown={(event) => props.onNodeDown(event, node)}
    >
      <div className="wf-node-head">
        <Icon className="wf-node-icon" aria-hidden="true" />
        <span className="wf-node-title">{nodeTitle(node)}</span>
      </div>
      <div className="wf-node-line">
        <span className="wf-node-text">{nodeLine(node, props.base)}</span>
        {node.kind === 'agent' && node.can_edit ? (
          <span className="wf-node-badge" title="This agent can edit files">
            <Pencil aria-hidden="true" />
            Can edit
          </span>
        ) : null}
      </div>
      <div className="wf-node-state">
        {run ? (
          <span>{runLine(run)}</span>
        ) : props.editing && issue ? (
          <span className="wf-node-problem">{issue.text}</span>
        ) : note ? (
          <span className="wf-node-note">{note}</span>
        ) : null}
      </div>
      {props.editing ? (
        <CardActions
          node={node}
          focusable={props.tabStop}
          onEdit={props.onEdit}
          onExecute={props.onExecute}
          onRemove={props.onRemove}
        />
      ) : null}
      {node.kind !== 'manual' ? <span className="wf-port in" aria-hidden="true" /> : null}
      <span
        className="wf-port out"
        title={props.editing ? 'Drag to connect, or to add a node' : undefined}
        onPointerDown={(event) => props.onPortDown(event, node)}
      />
    </div>
  );
  return (
    <NodeMenu
      node={node.id}
      title={nodeTitle(node)}
      disabled={!props.editing}
      onEdit={props.onEdit}
      onRemove={props.onRemove}
    >
      {card}
    </NodeMenu>
  );
});

function stop(event: SyntheticEvent): void {
  event.stopPropagation();
}

/**
 * The row of actions over a card: it shows on a hover, on the focus and on the selected card. Only
 * the buttons of the card that Tab goes to are in the order of Tab.
 */
function CardActions(props: {
  node: WorkflowNode;
  focusable: boolean;
  onEdit: (node: string) => void;
  onExecute: (node: string) => void;
  onRemove: (node: string) => void;
}) {
  const { node } = props;
  const action = (tip: string, Icon: typeof Bot, run: (id: string) => void, danger = false) => (
    <SignButton
      tip={tip}
      className={cn('wf-action', { danger })}
      tabIndex={props.focusable ? 0 : -1}
      // A press on a button must not select the card, start a drag or take the pointer.
      onPointerDown={stop}
      onDoubleClick={stop}
      onKeyDown={(event) => {
        // Enter and Space press the button; they must not open the details of the card.
        if (event.key === 'Enter' || event.key === ' ') event.stopPropagation();
      }}
      onClick={() => run(node.id)}
    >
      <Icon aria-hidden="true" />
    </SignButton>
  );
  return (
    <div className="wf-actions" role="toolbar" aria-label={`Actions of ${nodeTitle(node)}`}>
      {action('Edit', Pencil, props.onEdit)}
      {node.kind !== 'manual' ? action('Execute this node', Play, props.onExecute) : null}
      {node.kind !== 'manual' ? action('Delete (⌫)', Trash2, props.onRemove, true) : null}
    </div>
  );
}

/** The menu of a card: a right click opens it at the pointer. An execution has no menu. */
function NodeMenu(props: {
  node: string;
  title: string;
  disabled: boolean;
  onEdit: (node: string) => void;
  onRemove: (node: string) => void;
  children: ReactElement;
}) {
  const [open, setOpen] = useState(false);
  useLayer(open);
  return (
    <ContextMenu onOpenChange={setOpen}>
      <ContextMenuTrigger asChild disabled={props.disabled}>
        {props.children}
      </ContextMenuTrigger>
      {/* The menu is in a portal, but its React events bubble to the canvas: a press would start
          a pan and take the pointer, and a key would go to the keys of the canvas. */}
      <ContextMenuContent
        aria-label={`Actions of ${props.title}`}
        className="w-[200px]"
        onPointerDown={stop}
        onPointerMove={stop}
        onPointerUp={stop}
        onKeyDown={stop}
        onDoubleClick={stop}
        onContextMenu={stop}
      >
        <ContextMenuItem onSelect={() => props.onEdit(props.node)}>Edit</ContextMenuItem>
        <ContextMenuSeparator />
        <ContextMenuItem variant="destructive" onSelect={() => props.onRemove(props.node)}>
          Delete
          <ContextMenuShortcut>⌫</ContextMenuShortcut>
        </ContextMenuItem>
      </ContextMenuContent>
    </ContextMenu>
  );
}

/** The `?` button at the corner of the canvas: a popover with the keys and the gestures. */
function KeysHelp() {
  const [open, setOpen] = useState(false);
  useLayer(open);
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <Tip text="Keys and gestures" side="top" hidden={open}>
        <PopoverTrigger asChild>
          <button type="button" className="wf-help" aria-label="Keys and gestures">
            <CircleHelp aria-hidden="true" />
          </button>
        </PopoverTrigger>
      </Tip>
      <PopoverContent
        side="top"
        align="end"
        className="w-[300px] p-2"
        aria-label="Keys and gestures"
        // The popover is in a portal, but its React events bubble to the view: Escape must close
        // only the popover. Radix closes it with a listener of the document.
        onKeyDown={stop}
      >
        <dl className="wf-keys">
          {KEYS.map(([key, what]) => (
            <div key={key}>
              <dt>
                <Kbd>{key}</Kbd>
              </dt>
              <dd>{what}</dd>
            </div>
          ))}
        </dl>
      </PopoverContent>
    </Popover>
  );
}

export function Canvas(props: CanvasProps) {
  const area = useRef<HTMLDivElement>(null);
  // The handlers of the pointer read and write the view, the drag and the move at once, before
  // the next render shows them.
  const [view] = useState(() => createValue<View>(HOME));
  const [drag] = useState(() => createValue<Drag | null>(null));
  // Where a card is while the person drags it, until the core answers the save.
  const [moving] = useState(() => createValue<{ id: string; at: Point } | null>(null));
  const [edge, setEdge] = useState<string | null>(null);
  const shownView = useValue(view);
  const moved = useValue(moving);
  const panning = useSelect(drag, (current) => current?.kind === 'pan');
  const wiring = useSelect(drag, (current) => (current?.kind === 'wire' ? current : null));
  const latest = useLatest(props);
  const editing = props.execution === undefined;

  const nodes = props.graph.nodes.map((node) =>
    moved && node.id === moved.id ? { ...node, x: moved.at.x, y: moved.at.y } : node,
  );
  const byId = new Map(nodes.map((node) => [node.id, node]));
  const lines = edges(props.graph).flatMap((e) => {
    const from = byId.get(e.from);
    const to = byId.get(e.to);
    return from && to ? [{ ...e, a: portOut(from), b: portIn(to) }] : [];
  });
  // The dashed stubs with a `+` at the outputs that go to no node, while the canvas edits.
  const open = editing ? openOutputs(props.graph) : new Set<string>();
  const stubs = nodes
    .filter((node) => open.has(node.id))
    .map((node) => ({ node, ...stubOf(node) }));
  const runOf = (id: string) => props.execution?.nodes.find((node) => node.node === id);
  const active = new Set(
    (props.execution?.nodes ?? []).filter((n) => isActive(n.state)).map((n) => n.node),
  );
  const banded = stageBands(props.stages, nodes, active);

  // A new graph from the core ends the drag of a card.
  const firstGraph = useRef(true);
  useEffect(() => {
    if (firstGraph.current) {
      firstGraph.current = false;
      return;
    }
    moving.set(null);
  }, [props.graph, moving]);

  const fit = useCallback((): void => {
    const element = area.current;
    if (!element) return;
    const box = element.getBoundingClientRect();
    const { graph, execution } = latest.current;
    const stubbed = execution === undefined ? openOutputs(graph) : undefined;
    view.set(fitView(graph.nodes, box.width, box.height, stubbed));
  }, [latest, view]);
  // A workflow or an execution that opens shows whole.
  const { fitKey } = props;
  useEffect(() => {
    queueMicrotask(fit);
  }, [fitKey, fit]);

  const local = useCallback((event: { clientX: number; clientY: number }): Point => {
    const box = area.current?.getBoundingClientRect();
    return { x: event.clientX - (box?.left ?? 0), y: event.clientY - (box?.top ?? 0) };
  }, []);
  const zoomBy = useCallback(
    (factor: number, at?: Point): void => {
      const box = area.current?.getBoundingClientRect();
      const center = at ?? { x: (box?.width ?? 0) / 2, y: (box?.height ?? 0) / 2 };
      view.set(zoomAt(view.get(), center, factor));
    },
    [view],
  );

  useEffect(() => {
    const element = area.current;
    // A wheel without a modifier pans, and a pinch or the mod key zooms. The listener is not
    // passive, so the page does not scroll.
    const onWheel = (event: WheelEvent): void => {
      event.preventDefault();
      if (event.ctrlKey || event.metaKey) {
        zoomBy(Math.exp(-event.deltaY / 200), local(event));
      } else {
        const before = view.get();
        view.set({
          ...before,
          x: before.x - event.deltaX,
          y: before.y - event.deltaY,
        });
      }
    };
    element?.addEventListener('wheel', onWheel, { passive: false });
    return () => element?.removeEventListener('wheel', onWheel);
  }, [local, zoomBy, view]);

  const onAreaDown = (event: PointerEvent): void => {
    if (event.button !== 0) return;
    capture(area.current, event);
    setEdge(null);
    drag.set({
      kind: 'pan',
      pointer: event.pointerId,
      start: local(event),
      origin: view.get(),
      moved: false,
    });
  };

  const onNodeDown = useCallback(
    (event: PointerEvent, node: WorkflowNode): void => {
      if (event.button !== 0) return;
      event.stopPropagation();
      setEdge(null);
      latest.current.onSelect(node.id);
      (event.currentTarget as HTMLElement).focus({ preventScroll: true });
      if (latest.current.execution !== undefined) return;
      capture(area.current, event);
      drag.set({
        kind: 'node',
        pointer: event.pointerId,
        id: node.id,
        start: local(event),
        origin: { x: node.x, y: node.y },
        moved: false,
      });
    },
    [latest, drag, local],
  );

  const onEdit = useCallback((node: string) => latest.current.onOpen(node), [latest]);
  const onRemove = useCallback((node: string) => latest.current.onDelete(node), [latest]);
  const onExecute = useCallback((node: string) => latest.current.onExecuteNode(node), [latest]);

  const onPortDown = useCallback(
    (event: PointerEvent, node: WorkflowNode): void => {
      if (event.button !== 0 || latest.current.execution !== undefined) return;
      event.stopPropagation();
      capture(area.current, event);
      drag.set({ kind: 'wire', pointer: event.pointerId, from: node.id, to: portOut(node) });
    },
    [latest, drag],
  );

  const onMoveEvent = (event: PointerEvent): void => {
    const current = drag.get();
    if (!current || current.pointer !== event.pointerId) return;
    const at = local(event);
    if (current.kind === 'pan') {
      const dx = at.x - current.start.x;
      const dy = at.y - current.start.y;
      if (!current.moved && !isDrag(dx, dy)) return;
      drag.set({ ...current, moved: true });
      view.set({ ...current.origin, x: current.origin.x + dx, y: current.origin.y + dy });
    } else if (current.kind === 'node') {
      const dx = (at.x - current.start.x) / view.get().zoom;
      const dy = (at.y - current.start.y) / view.get().zoom;
      if (!current.moved && !isDrag(dx, dy)) return;
      drag.set({ ...current, moved: true });
      moving.set({ id: current.id, at: { x: current.origin.x + dx, y: current.origin.y + dy } });
    } else {
      drag.set({ ...current, to: toCanvas(view.get(), at) });
    }
  };

  const onUp = (event: PointerEvent): void => {
    const current = drag.get();
    if (!current || current.pointer !== event.pointerId) return;
    drag.set(null);
    if (current.kind === 'pan') {
      if (!current.moved) props.onSelect(null);
    } else if (current.kind === 'node') {
      const moved = moving.get();
      if (current.moved && moved) props.onMove(current.id, moved.at);
      else moving.set(null);
    } else {
      const at = toCanvas(view.get(), local(event));
      const target = nodeAt(nodes, at);
      if (target && target.id !== current.from) props.onConnect(current.from, target.id);
      else if (!target) props.onPick({ x: event.clientX, y: event.clientY }, at, current.from);
    }
  };

  /** Selects a card, gives it the focus, and pans so that the whole card shows. */
  const goTo = (node: WorkflowNode): void => {
    props.onSelect(node.id);
    const element = area.current;
    if (!element) return;
    const box = element.getBoundingClientRect();
    const current = view.get();
    const margin = 24;
    const left = node.x * current.zoom + current.x;
    const top = node.y * current.zoom + current.y;
    const right = left + NODE_W * current.zoom;
    const bottom = top + NODE_H * current.zoom;
    let dx = 0;
    let dy = 0;
    if (left < margin) dx = margin - left;
    else if (right > box.width - margin) dx = box.width - margin - right;
    if (top < margin) dy = margin - top;
    else if (bottom > box.height - margin) dy = box.height - margin - bottom;
    if (dx || dy) view.set({ ...current, x: current.x + dx, y: current.y + dy });
    element
      .querySelector<HTMLElement>(`[data-node="${CSS.escape(node.id)}"]`)
      ?.focus({ preventScroll: true });
  };

  /** Opens the node picker in the middle of the canvas, after the selected card. */
  const pickInMiddle = (): void => {
    const box = area.current?.getBoundingClientRect();
    const screen = {
      x: (box?.left ?? 0) + (box?.width ?? 0) / 2,
      y: (box?.top ?? 0) + (box?.height ?? 0) / 2,
    };
    const middle = { x: (box?.width ?? 0) / 2, y: (box?.height ?? 0) / 2 };
    props.onPick(screen, toCanvas(view.get(), middle), props.selected ?? undefined);
  };

  const onKey = (event: KeyboardEvent): void => {
    const mod = event.metaKey || event.ctrlKey || event.altKey;
    const direction = ARROWS[event.key];
    if (direction && !mod) {
      event.preventDefault();
      const from = nodes.find((n) => n.id === props.selected);
      const next = from ? nodeToward(nodes, from, direction) : nodes[0];
      if (next) goTo(next);
      return;
    }
    if (event.key === 'Enter' && !mod && props.selected) {
      event.preventDefault();
      props.onOpen(props.selected);
      return;
    }
    if ((event.metaKey || event.ctrlKey) && event.key === '0') {
      event.preventDefault();
      fit();
      return;
    }
    if (!editing) return;
    if (event.key === 'Delete' || event.key === 'Backspace') {
      const line = lines.find((l) => l.key === edge);
      if (line) {
        event.preventDefault();
        props.onDisconnect(line.from, line.to);
        setEdge(null);
      } else if (props.selected) {
        event.preventDefault();
        props.onDelete(props.selected);
        area.current?.focus();
      }
    } else if (event.key.toLowerCase() === 'n' && !mod && !event.shiftKey) {
      event.preventDefault();
      pickInMiddle();
    }
  };

  const wireFrom = wiring ? byId.get(wiring.from) : undefined;
  const wire = wiring && wireFrom ? edgePath(portOut(wireFrom), wiring.to) : null;

  const zoomText = `${Math.round(shownView.zoom * 100)} %`;
  const size = 20 * shownView.zoom;
  const grid = {
    backgroundSize: `${size}px ${size}px`,
    backgroundPosition: `${shownView.x}px ${shownView.y}px`,
  };

  return (
    <div className="wf-canvas-wrap">
      <div
        className={cn('wf-canvas', { panning, readonly: !editing })}
        style={grid}
        tabIndex={0}
        role="application"
        aria-label={editing ? 'Workflow canvas' : 'Execution canvas'}
        ref={area}
        onPointerDown={onAreaDown}
        onPointerMove={onMoveEvent}
        onPointerUp={onUp}
        onDoubleClick={(event) => {
          // The canvas has the capture of the pointer, so it gets the double-click of a card.
          const found = nodeAt(nodes, toCanvas(view.get(), local(event)));
          if (found) props.onOpen(found.id);
        }}
        onContextMenu={(event) => {
          if (!editing) return;
          event.preventDefault();
          const at = toCanvas(view.get(), local(event));
          // A right click on a card selects it, and the card opens its own menu.
          const found = nodeAt(nodes, at);
          if (found) {
            props.onSelect(found.id);
            return;
          }
          props.onPick({ x: event.clientX, y: event.clientY }, at);
        }}
        onPointerCancel={() => {
          drag.set(null);
          moving.set(null);
        }}
        onKeyDown={onKey}
      >
        <div
          className="wf-world"
          style={{
            transform: `translate(${shownView.x}px, ${shownView.y}px) scale(${shownView.zoom})`,
          }}
        >
          {banded
            ? banded.bands.map((band) => (
                <div
                  key={band.number}
                  className={cn('wf-band', { active: band.active })}
                  style={{
                    left: `${band.left}px`,
                    top: `${banded.top}px`,
                    width: `${band.right - band.left}px`,
                    height: `${banded.bottom - banded.top}px`,
                  }}
                  aria-hidden="true"
                >
                  <span className="wf-band-label">
                    <span className="wf-band-number">{band.number}</span>
                    {band.label}
                  </span>
                </div>
              ))
            : null}
          <svg className="wf-edges" aria-hidden="true">
            {lines.map((line) => {
              const from = runOf(line.from);
              const flowing = from?.state === 'done';
              return (
                <g
                  key={line.key}
                  className={cn({ selected: edge === line.key, flowing }) || undefined}
                >
                  <path className="wf-edge" d={edgePath(line.a, line.b)} />
                  <path
                    className="wf-edge-hit"
                    d={edgePath(line.a, line.b)}
                    onPointerDown={(event) => {
                      if (!editing) return;
                      event.stopPropagation();
                      props.onSelect(null);
                      setEdge(line.key);
                      area.current?.focus();
                    }}
                  />
                </g>
              );
            })}
            {stubs.map(({ node, end }) => (
              <path
                key={node.id}
                className="wf-stub"
                d={`M ${portOut(node).x} ${portOut(node).y} L ${end.x} ${end.y}`}
              />
            ))}
            {wire ? <path className="wf-edge wf-wire" d={wire} /> : null}
          </svg>
          {editing
            ? lines
                .filter((l) => l.key === edge)
                .map((line) => {
                  const middle = edgeMiddle(line.a, line.b);
                  return (
                    <SignButton
                      key={line.key}
                      tip="Remove the connection (Delete)"
                      className="wf-edge-remove"
                      style={{ left: `${middle.x}px`, top: `${middle.y}px` }}
                      onPointerDown={(event) => event.stopPropagation()}
                      onClick={() => {
                        props.onDisconnect(line.from, line.to);
                        setEdge(null);
                      }}
                    >
                      ×
                    </SignButton>
                  );
                })
            : null}
          {nodes.map((node) => (
            <NodeCard
              key={node.id}
              node={node}
              run={runOf(node.id)}
              issue={problemsOf(props.problems, node.id)[0]}
              selected={props.selected === node.id}
              tabStop={
                props.selected === node.id || (!byId.has(props.selected ?? '') && node === nodes[0])
              }
              editing={editing}
              base={props.base}
              onNodeDown={onNodeDown}
              onPortDown={onPortDown}
              onEdit={onEdit}
              onRemove={onRemove}
              onExecute={onExecute}
            />
          ))}
          {stubs.map(({ node, end, next }) => (
            <SignButton
              key={node.id}
              tip={`Add a node after ${nodeTitle(node)}`}
              className="wf-stub-add"
              style={{ left: `${end.x}px`, top: `${end.y}px` }}
              onPointerDown={stop}
              onDoubleClick={stop}
              onClick={(event) => {
                const box = event.currentTarget.getBoundingClientRect();
                props.onPick({ x: box.right + 4, y: box.top }, next, node.id);
              }}
            >
              <Plus aria-hidden="true" />
            </SignButton>
          ))}
        </div>
      </div>
      <div className="wf-toolbar" role="toolbar" aria-label="Canvas">
        {editing ? (
          <ToolButton
            title="Add a node (N)"
            onClick={(event) => {
              // The picker opens at the button. Radix puts it above when there is no room below.
              const button = event.currentTarget.getBoundingClientRect();
              const box = area.current?.getBoundingClientRect();
              const middle = { x: (box?.width ?? 0) / 2, y: (box?.height ?? 0) / 2 };
              props.onPick(
                { x: button.left, y: button.top },
                toCanvas(view.get(), middle),
                props.selected ?? undefined,
              );
            }}
          >
            <Plus aria-hidden="true" />
            Add
          </ToolButton>
        ) : null}
        <Tip text="Zoom out" side="top">
          <ToolButton aria-label="Zoom out" onClick={() => zoomBy(1 / 1.25)}>
            <Minus aria-hidden="true" />
          </ToolButton>
        </Tip>
        <span className="wf-zoom">{zoomText}</span>
        <Tip text="Zoom in" side="top">
          <ToolButton aria-label="Zoom in" onClick={() => zoomBy(1.25)}>
            <Plus aria-hidden="true" />
          </ToolButton>
        </Tip>
        <ToolButton title="Show the whole workflow (⌘0)" onClick={fit}>
          Fit
        </ToolButton>
        {editing ? (
          <ToolButton title="Put the nodes in columns" onClick={() => props.onTidy()}>
            Tidy up
          </ToolButton>
        ) : null}
      </div>
      {editing ? <KeysHelp /> : null}
    </div>
  );
}
