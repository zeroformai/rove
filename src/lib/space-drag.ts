import { nextTick, onScopeDispose, shallowRef, watch, type Ref } from "vue";
import { useBrowser } from "../stores/browser";
import { createDragTilt, dragThreshold, dropMotion } from "./drag-motion";
import { favoriteUrl } from "./favorites";
import type { TabRow } from "./tab-rows";
import type { Command } from "./types";

interface Drop {
  spaceId: string;
  index: number;
  pinned?: boolean;
  folderId?: string;
  intoFolder?: string;
  command: Command;
}
interface Drag {
  key: string;
  space: string;
  row?: TabRow;
  canPin?: boolean;
  drop?: Drop;
  phase: "moving" | "settling" | "committed";
}

// Read layout offsets, never the animated transforms of the moving neighbours.
// The invisible source occupies the prospective slot, so holding still can't
// flip the insertion point back and forth.
function target(board: HTMLElement, x: number, y: number, drag: Drag): Drop | undefined {
  const hit = document.elementFromPoint(x, y);
  if (!hit || !board.contains(hit)) return;
  const { row, key } = drag;
  if (!row) {
    const cards = [...board.querySelectorAll<HTMLElement>(".space-column")].filter(card => card.dataset.space !== key);
    const left = board.getBoundingClientRect().left - board.scrollLeft;
    const at = cards.findIndex(card => x < left + card.offsetLeft + card.offsetWidth / 2);
    const anchor = at < 0 ? cards.at(-1) : cards[at];
    if (!anchor) return;
    return { spaceId: key, index: at < 0 ? cards.length : at,
      command: { type: "spaceReorder", id: key, before: anchor.dataset.space, after: at < 0 } };
  }
  const card = hit.closest<HTMLElement>(".space-column");
  if (!card) return;
  const spaceId = card.dataset.space!;
  const pins = card.querySelector<HTMLElement>(".space-pins")!;
  const tabs = card.querySelector<HTMLElement>(".space-tabs")!;
  // The header also accepts pins when the pinned section is empty.
  const pinned = y < pins.getBoundingClientRect().bottom;
  if (pinned && !drag.canPin) return;
  const list = pinned ? pins : tabs;
  const top = list.getBoundingClientRect().top;
  const slot = list.querySelector<HTMLElement>(".space-source");
  if (slot && y >= top + slot.offsetTop && y < top + slot.offsetTop + slot.offsetHeight) return drag.drop;
  const items = [...list.querySelectorAll<HTMLElement>("button")].filter(item => item.dataset.page !== key);
  const at = items.findIndex(item => y < top + item.offsetTop + item.offsetHeight / 2);
  const index = at < 0 ? items.length : at;
  if (!pinned) {
    const partner = row.tab.bookmarkId ? undefined : row.panes?.find(t => t.id !== row.tab.id)?.id;
    return { spaceId, index, pinned, command: { type: "tabPlace", id: key, spaceId, partner, before: items[index]?.dataset.page } };
  }
  const folder = items.find(item => item.dataset.folder && Math.abs(y - top - item.offsetTop - item.offsetHeight / 2) < item.offsetHeight / 4);
  if (folder) {
    const intoFolder = folder.dataset.folder!;
    let end = items.indexOf(folder) + 1;
    while (items[end]?.dataset.parent === intoFolder) end++;
    return { spaceId, index: end, pinned, intoFolder, folderId: intoFolder,
      command: { type: "pinPlace", id: key, spaceId, folderId: intoFolder } };
  }
  const next = items[index];
  const previous = items[index - 1];
  // The lower half of a folder's last child is still inside that folder.
  const appendChild = previous?.dataset.parent && !next?.dataset.parent && y < top + previous.offsetTop + previous.offsetHeight;
  const anchor = appendChild ? previous : next ?? items.filter(item => !item.dataset.parent).at(-1);
  const folderId = anchor?.dataset.parent;
  return { spaceId, index, pinned, folderId, command: { type: "pinPlace", id: key, spaceId, folderId,
    before: anchor?.dataset.page ?? anchor?.dataset.folder, after: !next || !!appendChild } };
}

function edgeScroll(el: HTMLElement, position: number, horizontal: boolean) {
  const r = el.getBoundingClientRect();
  const start = horizontal ? r.left : r.top, end = horizontal ? r.right : r.bottom;
  const delta = Math.min(0, position - start - 32) + Math.max(0, position - end + 32);
  const axis = horizontal ? "scrollLeft" : "scrollTop";
  const old = el[axis];
  if (delta) el[axis] += Math.max(-14, Math.min(14, delta * .35));
  return old !== el[axis];
}

export function useSpaceDrag(board: Ref<HTMLElement | undefined>) {
  const b = useBrowser();
  const drag = shallowRef<Drag>();
  const reduced = matchMedia("(prefers-reduced-motion: reduce)");
  const enabled = (id: "tabTilt" | "tabDrop") => b.animationOn(id) && !b.settings.reduceMotion && !reduced.matches;
  const channel = window.__ERA_DRAG_CHANNEL__ ? new BroadcastChannel(window.__ERA_DRAG_CHANNEL__) : null;
  let cancel: (() => void) | undefined;
  onScopeDispose(() => { cancel?.(); channel?.close(); });
  watch([() => b.libraryOpen, () => b.librarySpaces], () => cancel?.());

  function press(event: PointerEvent, space: string, row?: TabRow) {
    if (!event.isPrimary || event.button !== 0 || !board.value) return;
    cancel?.();
    const root = board.value;
    const button = event.currentTarget as HTMLElement;
    const source = row ? button : button.closest<HTMLElement>(".space-column")!;
    const key = row?.tab.bookmarkId ?? row?.tab.id ?? space;
    const bounds = source.getBoundingClientRect();
    const { pointerId, clientX: startX, clientY: startY } = event;
    let x = startX, y = startY, frame = 0;
    let ghost: HTMLElement | undefined, tilt: ReturnType<typeof createDragTilt> | undefined;
    let timer: number | undefined;
    const listeners = new AbortController();
    const options = { signal: listeners.signal, capture: true };
    const id = "spaces-" + performance.now();
    function publish() {
      if (ghost) channel?.postMessage({ id, style: ghost.style.cssText, classes: ghost.className });
    }
    function updateTarget() {
      const current = drag.value!;
      const next = target(root, x, y, current);
      const last = current.drop;
      if (next?.spaceId !== last?.spaceId || next?.index !== last?.index || next?.pinned !== last?.pinned ||
          next?.folderId !== last?.folderId || next?.intoFolder !== last?.intoFolder) {
        drag.value = { ...current, drop: next };
      }
    }
    function schedule() {
      if (!frame) frame = requestAnimationFrame(refresh);
    }
    function refresh(now: number) {
      frame = 0;
      if (!ghost) return;
      if (tilt && !enabled("tabTilt")) tilt = undefined;
      const rotation = tilt?.(x, y, now);
      ghost.style.transform = `translate3d(${x - startX}px, ${y - startY}px, 0)` +
        (rotation?.angle ? ` rotate(${rotation.angle}deg)` : "");
      publish();
      const horizontal = edgeScroll(root, x, true);
      const pages = document.elementFromPoint(x, y)?.closest<HTMLElement>(".space-pages");
      const vertical = row && pages && root.contains(pages) && edgeScroll(pages, y, false);
      if (horizontal || vertical) updateTarget();
      if (horizontal || vertical || rotation?.moving) schedule();
    }
    function move(e: PointerEvent) {
      if (e.pointerId !== pointerId) return;
      if (!(e.buttons & 1)) return reset();
      x = e.clientX;
      y = e.clientY;
      if (!ghost) {
        if (Math.hypot(x - startX, y - startY) < dragThreshold || !source.isConnected) return;
        if (enabled("tabTilt")) tilt = createDragTilt({ x: startX, y: startY });
        ghost = source.cloneNode(true) as HTMLElement;
        ghost.inert = true;
        ghost.classList.add("space-ghost");
        Object.assign(ghost.style, { left: bounds.left + "px", top: bounds.top + "px",
          width: bounds.width + "px", height: bounds.height + "px",
          transformOrigin: `${startX - bounds.left}px ${startY - bounds.top}px` });
        document.body.appendChild(ghost);
        const scrollTop = source.querySelector(".space-pages")?.scrollTop;
        if (scrollTop) ghost.querySelector(".space-pages")!.scrollTop = scrollTop;
        // Mirror the sidebar's popup handoff above the native web page.
        if (channel) {
          channel.onmessage = ({ data }) => {
            if (data.id !== id || !ghost) return;
            if (data.wheel) {
              document.elementFromPoint(x, y)?.closest(".space-pages")?.scrollBy(0, data.wheel.deltaY);
            } else ghost.remove();
          };
          channel.postMessage({ id, html: ghost.outerHTML, scrollTop });
        }
        root.setPointerCapture(pointerId);
        let canPin = !!row?.tab.bookmarkId;
        if (row && !canPin) {
          try { canPin = (row.panes ?? [row.tab]).every(t => /^https?:\/\//i.test(t.url) && favoriteUrl(t.url)); }
          catch { canPin = false; }
        }
        drag.value = { key, space, row, canPin, phase: "moving" };
      }
      updateTarget();
      schedule();
    }
    function clearPreview() {
      listeners.abort();
      cancelAnimationFrame(frame);
      if (ghost && channel) {
        channel.onmessage = null;
        channel.postMessage({ id, end: true });
      }
      ghost?.remove();
      ghost = undefined;
    }
    function reset() {
      clearPreview();
      clearTimeout(timer);
      drag.value = undefined;
      cancel = undefined;
    }
    function release(e: PointerEvent) {
      if (e.pointerId !== pointerId || e.button !== 0) return;
      if (!ghost) return reset();
      x = e.clientX;
      y = e.clientY;
      listeners.abort();
      cancelAnimationFrame(frame);
      updateTarget();
      for (const item of root.querySelectorAll(".tab-move")) {
        for (const animation of item.getAnimations()) {
          if (animation instanceof CSSTransition && animation.transitionProperty === "transform") animation.finish();
        }
      }
      const current = drag.value!;
      const drop = current.drop;
      drag.value = { ...current, phase: "settling" };
      // A second press or closing the Library must still commit a released drop.
      function finish() {
        if (cancel !== interrupt) return;
        if (!drop) return reset();
        clearPreview();
        cancel = reset;
        drag.value = { ...current, phase: "committed" };
        timer = window.setTimeout(reset, 600);
        b.send(drop.command);
      }
      function interrupt() {
        finish();
        reset();
      }
      cancel = interrupt;
      if (!enabled("tabDrop")) return finish();
      void nextTick(() => {
        if (cancel !== interrupt || !ghost) return;
        const slot = root.querySelector<HTMLElement>(".space-source");
        if (!slot) return finish();
        const rect = slot.getBoundingClientRect();
        const step = dropMotion(ghost, x - startX, y - startY, rect.left - bounds.left, rect.top - bounds.top);
        function settle(now: number) {
          if (!step(now)) return finish();
          publish();
          frame = requestAnimationFrame(settle);
        }
        settle(performance.now());
      });
    }
    cancel = reset;
    window.addEventListener("pointermove", move, options);
    window.addEventListener("pointerup", release, options);
    window.addEventListener("keydown", e => {
      if (e.key === "Escape") {
        e.preventDefault();
        reset();
      }
    }, options);
    root.addEventListener("scroll", () => { if (ghost) updateTarget(); }, options);
    window.addEventListener("pointercancel", reset, options);
    window.addEventListener("blur", reset, { signal: listeners.signal });
    root.addEventListener("lostpointercapture", e => {
      if (e.target === root && e.pointerId === pointerId) reset();
    }, { signal: listeners.signal });
  }
  return { press, drag, acknowledge: () => { if (drag.value?.phase === "committed") cancel?.(); } };
}
