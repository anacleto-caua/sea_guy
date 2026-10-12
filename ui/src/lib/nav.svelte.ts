// App-wide navigation with back/forward history (mouse 4/5), like a browser.
// Pages stay mounted; this only decides which tab and which show is visible.

export type Tab = "library" | "search" | "downloads" | "settings";
/** A show page can open straight on one of its panels. */
export type Panel = "langs" | "fix" | null;

export interface Location {
  tab: Tab;
  /** Show open in the Library tab, if any. */
  media: number | null;
  panel: Panel;
}

const same = (a: Location, b: Location) => a.tab === b.tab && a.media === b.media && a.panel === b.panel;

class Nav {
  loc = $state<Location>({ tab: "library", media: null, panel: null });
  #back: Location[] = [];
  #forward: Location[] = [];

  /** Go somewhere new; unspecified fields keep their value, the panel resets. */
  go(to: Partial<Location>) {
    const next = { ...this.loc, panel: null, ...to };
    if (same(next, this.loc)) return;
    this.#back.push(this.#settled());
    this.#forward = [];
    this.loc = next;
  }

  back() {
    const prev = this.#back.pop();
    if (!prev) return;
    this.#forward.push(this.#settled());
    this.loc = prev;
  }

  forward() {
    const next = this.#forward.pop();
    if (!next) return;
    this.#back.push(this.#settled());
    this.loc = next;
  }

  /** A show was deleted: drop it from history so back/forward skip it. */
  forget(media: number) {
    if (this.loc.media === media) this.loc = { ...this.loc, media: null, panel: null };
    // Both stacks end with the entry nearest the current one. Removing entries
    // can leave equal neighbours (Library, Library): collapse those too.
    const prune = (stack: Location[]) => {
      const out: Location[] = [];
      let last = this.loc;
      for (const l of [...stack].reverse()) {
        if (l.media === media || same(l, last)) continue;
        out.push(l);
        last = l;
      }
      return out.reverse();
    };
    this.#back = prune(this.#back);
    this.#forward = prune(this.#forward);
  }

  // Returning to a show shouldn't reopen the panel it was opened on.
  #settled(): Location {
    return { ...this.loc, panel: null };
  }
}

export const nav = new Nav();
