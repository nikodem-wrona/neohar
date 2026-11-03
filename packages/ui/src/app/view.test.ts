import { afterEach, describe, expect, it } from 'bun:test';
import { createViewState } from './view';

describe('the folds of the side columns', () => {
  it('opens both columns at the start', () => {
    const view = createViewState();
    expect(view.leftOpen.get()).toBe(true);
    expect(view.drawerOpen.get()).toBe(true);
  });

  it('opens a folded left column for the field of a workspace, because the field is in it', () => {
    const view = createViewState();
    view.leftOpen.set(false);
    view.pageAction('workspace.rename', { workspace: 'ws-1' });
    expect(view.leftOpen.get()).toBe(true);
    expect(view.renaming.get()).toEqual({ kind: 'workspace', id: 'ws-1', place: 'left' });
  });

  it('keeps the left column folded for the field of a tab, which is in the tab bar', () => {
    const view = createViewState();
    view.leftOpen.set(false);
    view.pageAction('tab.rename', { tab: 'tab-1' });
    expect(view.leftOpen.get()).toBe(false);
  });
});

describe('the Git view', () => {
  it('folds both columns while it shows and opens them again when it closes', () => {
    const view = createViewState();
    view.drawerOpen.set(false);
    view.openGit('/w/app');
    expect([view.gitOpen.get(), view.leftOpen.get(), view.drawerOpen.get()]).toEqual([
      true,
      false,
      false,
    ]);
    expect(view.gitTarget.get().folder).toBe('/w/app');
    view.closeGit();
    expect([view.gitOpen.get(), view.leftOpen.get(), view.drawerOpen.get()]).toEqual([
      false,
      true,
      false,
    ]);
  });

  it('takes a second request while it shows, and the command of the palette toggles it', () => {
    const view = createViewState();
    view.openGit('/w/app');
    const first = view.gitTarget.get().seq;
    view.openGit('/w/app');
    expect(view.gitTarget.get().seq).toBe(first + 1);
    view.pageAction('git.open');
    expect(view.gitOpen.get()).toBe(false);
    view.pageAction('git.open');
    expect([view.gitOpen.get(), view.gitTarget.get().folder]).toEqual([true, null]);
  });
});

describe('the Hermes view', () => {
  it('takes the place of the Git view and keeps the columns of before both', () => {
    const view = createViewState();
    view.drawerOpen.set(false);
    view.openGit('/w/app');
    view.openHermes();
    expect([
      view.gitOpen.get(),
      view.hermesOpen.get(),
      view.leftOpen.get(),
      view.drawerOpen.get(),
    ]).toEqual([false, true, false, false]);
    view.closeHermes();
    expect([view.hermesOpen.get(), view.leftOpen.get(), view.drawerOpen.get()]).toEqual([
      false,
      true,
      false,
    ]);
  });

  it('opens and closes with the command of the palette', () => {
    const view = createViewState();
    view.pageAction('hermes.open');
    expect(view.hermesOpen.get()).toBe(true);
    view.pageAction('hermes.open');
    expect(view.hermesOpen.get()).toBe(false);
  });
});

describe('a click on an agent or on the inbox', () => {
  it('closes the view that covers the panes and opens the columns of before', () => {
    for (const open of ['git.open', 'hermes.open']) {
      const view = createViewState();
      view.drawerOpen.set(false);
      view.pageAction(open);
      view.showPanes();
      expect([
        view.gitOpen.get(),
        view.hermesOpen.get(),
        view.leftOpen.get(),
        view.drawerOpen.get(),
      ]).toEqual([false, false, true, false]);
    }
  });

  it('closes the view for the inbox and shows the inbox in the drawer', () => {
    const view = createViewState();
    view.drawerTab.set('files');
    view.openGit();
    view.showDrawer('inbox');
    expect([view.gitOpen.get(), view.drawerOpen.get(), view.drawerTab.get()]).toEqual([
      false,
      true,
      'inbox',
    ]);
    view.openHermes();
    view.pageAction('inbox.open');
    expect([view.hermesOpen.get(), view.drawerOpen.get()]).toEqual([false, true]);
  });

  it('keeps the view for another tab of the drawer', () => {
    const view = createViewState();
    view.openGit();
    view.showDrawer('files');
    expect([view.gitOpen.get(), view.drawerOpen.get()]).toEqual([true, true]);
  });
});

describe('the widths of the side columns', () => {
  const kept = new Map<string, string>();
  const storage = {
    getItem: (key: string) => kept.get(key) ?? null,
    setItem: (key: string, value: string) => void kept.set(key, value),
  };
  const global = globalThis as { localStorage?: unknown };
  const before = global.localStorage;
  afterEach(() => {
    kept.clear();
    global.localStorage = before;
  });

  it('starts the left column at 28 characters', () => {
    global.localStorage = storage;
    expect(createViewState().columns.get()).toEqual({
      left: 28,
      drawer: 44,
      gitSide: 44,
      gitFiles: 34,
    });
  });

  it('keeps a width that the person set for the monitor, under the same key', () => {
    global.localStorage = storage;
    kept.set('neohar.columns', JSON.stringify({ monitor: 46, drawer: 50 }));
    const view = createViewState();
    expect(view.columns.get()).toEqual({ left: 46, drawer: 50, gitSide: 44, gitFiles: 34 });
    view.setColumn('left', 30);
    expect(JSON.parse(kept.get('neohar.columns') ?? '{}')).toEqual({
      monitor: 30,
      drawer: 50,
      git_side: 44,
      git_files: 34,
    });
  });

  it('keeps the widths of the Git view in their limits', () => {
    global.localStorage = storage;
    kept.set('neohar.columns', JSON.stringify({ git_side: 500, git_files: 3 }));
    const view = createViewState();
    expect(view.columns.get().gitSide).toBe(96);
    expect(view.columns.get().gitFiles).toBe(24);
  });
});

describe('the values of the view', () => {
  it('tells a listener that a part changed', () => {
    const view = createViewState();
    const seen: boolean[] = [];
    view.leftOpen.subscribe(() => seen.push(view.leftOpen.get()));
    view.openGit();
    view.closeGit();
    expect(seen).toEqual([false, true]);
  });
});

describe('the layers of shadcn/ui', () => {
  it('counts the layers that are open, and a layer closes one time', () => {
    const view = createViewState();
    const first = view.openLayer();
    const second = view.openLayer();
    expect(view.layers.get()).toBe(2);
    first();
    first();
    expect(view.layers.get()).toBe(1);
    second();
    expect(view.layers.get()).toBe(0);
  });
});
