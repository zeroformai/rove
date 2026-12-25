import { inject, nextTick, onBeforeUnmount, onMounted, provide, ref, shallowRef, watch, type InjectionKey, type Ref } from "vue";
import { useBrowser } from "../stores/browser";
import { savedPage } from "./bookmarks";
import type { Rect } from "./types";

interface TabDrag {
  id: string;
  key: string;
  source: HTMLElement | null;
  target?: HTMLElement;
  folder: boolean;
  intoFolder?: string;
  index: number;
  dragging: boolean;
  overFavorites?: boolean;
}

interface TabDragContext {
  state: Ref<TabDrag | undefined>;
  committing: Ref<TabDrag | undefined>;
  acknowledgeReorder: () => void;
  menuOpen: Ref<boolean>;
}

interface Press {
  row: HTMLElement;
  pointerId: number;
  x: number;
  y: number;
}

const tabDragKey: InjectionKey<TabDragContext> = Symbol("sidebar-tab-drag");
export const useTabDrag = () => inject(tabDragKey);

const dragThreshold = 5;
const splitInset = 24;
const splitTravel = 48;
const scrollEdge = 36;
const maxScrollSpeed = 480;

// Sample once per paint so high-frequency pointer events don't amplify the tilt.
function createDragTilt(press: Press) {
  let previousX = press.x, previousY = press.y, previousTime = 0;
  let speed = 0, angle = 0, angularSpeed = 0;
  return (x: number, y: number, now: number) => {
    const dt = previousTime ? Math.max(1, Math.min(48, now - previousTime)) : 16;
    // Horizontal travel leads the rotation. Vertical reordering gives a softer swing.
    const travel = x - previousX - (y - previousY) * 0.55;
    previousX = x;
    previousY = y;
    previousTime = now;
    const change = (travel / dt - speed) * (1 - Math.exp(-dt / 42));
    speed += change;
    const acceleration = change / dt;
    const target = 6 * Math.tanh(speed * 0.62 + acceleration * 35);
    // Integrate the damped spring in small steps even when a frame is late.
    const steps = Math.ceil(dt / 8);
    const seconds = dt / steps / 1000;
    for (let i = 0; i < steps; i++) {
      angularSpeed += ((target - angle) * 1100 - angularSpeed * 49) * seconds;
      angle += angularSpeed * seconds;
    }
    if (Math.abs(speed) < 0.002 && Math.abs(angle) < 0.015 && Math.abs(angularSpeed) < 0.3) {
      speed = angle = angularSpeed = previousTime = 0;
    }
    return { angle, moving: previousTime !== 0 };
  };
}

function previewRect(rect: DOMRect, radius: number): Rect {
  return { x: rect.x, y: rect.y, width: rect.width, height: rect.height, corners: [radius, radius, radius, radius] };
}

function rowKey(row: HTMLElement) {
  return row.dataset.folderId || row.dataset.bookmarkId || row.dataset.tabId;
}

// Give both drag directions the same layout so the icons can move without scaling the text.
function favoritePreview(row: HTMLElement, titles: string[]) {
  const surface = document.createElement("div");
  surface.className = "tab-surface";
  row.querySelectorAll(".favorite-open > *").forEach((icon, index) => {
    const label = document.createElement("span");
    label.className = "tab-label";
    const picture = document.createElement("span");
    picture.className = "tab-picture";
    picture.append(icon.cloneNode(true));
    const title = document.createElement("span");
    title.className = "tab-title";
    title.textContent = titles[index] ?? "";
    label.append(picture, title);
    surface.append(label);
  });
  return surface;
}

/** Keep sorting local until release; the host only receives the final order. */
export function provideTabDrag(sidebar: Ref<HTMLElement | undefined>) {
  const b = useBrowser();
  const state = shallowRef<TabDrag>();
  const menuOpen = ref(false);
  let pressed: Press | undefined;
  let item: HTMLElement | undefined;
  // Windows hosts the page above the shell. Move the entire row to the
  // transparent popup once it acknowledges this drag, keeping capture here.
  const channel = window.__ERA_DRAG_CHANNEL__ ? new BroadcastChannel(window.__ERA_DRAG_CHANNEL__) : null;
  let dragId = 0;
  let itemRadius = 0;
  if (channel) channel.onmessage = ({ data }) => {
    if (!item || data.id !== dragId) return;
    if (data.wheel) wheel(new WheelEvent("wheel", data.wheel));
    else {
      item.remove();
      syncNativeRegions();
    }
  };
  let origin: DOMRect;
  let resizePreview = false;
  const reducedMotion = matchMedia("(prefers-reduced-motion: reduce)");
  let tilt: ReturnType<typeof createDragTilt> | undefined;
  const tiltEnabled = () => b.animationOn("tabTilt") && !b.settings.reduceMotion && !reducedMotion.matches;
  let pageArea: HTMLElement | null = null;
  let x = 0, y = 0;
  let frame = 0, lastFrame = 0;
  let lastRegions = "";
  let suppressClick = false;
  const committing = shallowRef<TabDrag>();
  let finishDrop: (() => void) | undefined;
  let resetTimer: ReturnType<typeof setTimeout> | undefined;

  function syncNativeRegions() {
    if (!b.native) return;
    const page = pageArea?.getBoundingClientRect();
    const bounds = item?.isConnected ? item.getBoundingClientRect() : null;
    const guide = item && pageArea?.querySelector<HTMLElement>(".split-drop-target");
    const guideBounds = guide?.getBoundingClientRect();
    // The WebView cutout must follow the animation even when the pointer stops.
    if (guide?.matches(".split-drop-enter-active, .split-drop-leave-active")) scheduleFrame();
    const rect = guideBounds?.width ? previewRect(guideBounds, 0) : null;
    const preview = bounds && page && bounds.right > page.left && bounds.left < page.right &&
      bounds.bottom > page.top && bounds.top < page.bottom ? previewRect(bounds, itemRadius) : null;
    const regions = JSON.stringify([rect, preview]);
    if (regions === lastRegions) return;
    lastRegions = regions;
    b.send({ type: "tabDropTarget", rect, preview });
  }

  function stopTracking() {
    const pointer = pressed?.pointerId;
    pressed = undefined;
    if (pointer !== undefined && sidebar.value?.hasPointerCapture(pointer)) {
      sidebar.value.releasePointerCapture(pointer);
    }
    cancelAnimationFrame(frame);
    frame = lastFrame = 0;
    tilt = undefined;
    document.removeEventListener("wheel", wheel, true);
    if (item) channel?.postMessage({ id: dragId, end: true });
    item?.remove();
    item = undefined;
    b.tabSplitGuide = undefined;
    menuOpen.value = false;
    b.dragging = false;
    if (lastRegions) syncNativeRegions();
    pageArea = null;
  }

  function reset() {
    // A new press or window blur must not discard an already released drop.
    finishDrop?.();
    clearTimeout(resetTimer);
    stopTracking();
    state.value = undefined;
    // Keep the handoff animation-free through the host's final list render.
    const drop = committing.value;
    if (drop) void nextTick(() => {
      if (committing.value === drop) committing.value = undefined;
    });
  }

  function press(event: PointerEvent) {
    if (event.button !== 0 || !event.isPrimary || event.pointerType === "touch") return;
    if (!(event.target instanceof Element) || event.target.closest("button:not(.favorite-open):not(.pin-folder-toggle)")) return;
    const row = event.target.closest<HTMLElement>(".tab-row, .favorite-tile, [data-pin-folder-header]");
    if (!row || !(row.dataset.tabId || row.dataset.bookmarkId || row.dataset.pinFolderHeader)) return;
    if (row.closest("[data-agent-pin-group]")) return;
    reset();
    pressed = { row, pointerId: event.pointerId, x: event.clientX, y: event.clientY };
  }

  function start(press: Press) {
    const { row, pointerId } = press;
    const id = (row.dataset.tabId || row.dataset.bookmarkId || row.dataset.pinFolderHeader)!;
    const key = row.dataset.bookmarkId || id;
    const rect = row.getBoundingClientRect();
    const favorite = row.matches(".favorite-tile");
    const folder = Boolean(row.dataset.pinFolderHeader);
    if (!folder && tiltEnabled()) tilt = createDragTilt(press);
    item = row.cloneNode(true) as HTMLElement;
    origin = rect;
    item.className = "tab-row tab-drag-item";
    if (favorite) {
      const mark = b.favoriteById.get(key);
      const partner = mark?.splitWith && b.favoriteById.get(mark.splitWith);
      item.replaceChildren(favoritePreview(row, [mark?.title ?? "", partner ? partner.title : ""]));
      item.classList.add("tab-drag-favorite");
      if (partner) item.classList.add("tab-row-split");
    }
    if (row.classList.contains("tab-row-split")) item.classList.add("tab-row-split");
    if (folder) item.classList.add("tab-drag-folder");
    for (const attribute of [...item.attributes]) {
      if (attribute.name !== "class") item.removeAttribute(attribute.name);
    }
    item.setAttribute("aria-hidden", "true");
    item.dataset.sidebarDensity = b.settings.sidebarDensity;
    item.inert = true;
    Object.assign(item.style, {
      width: `${rect.width}px`, height: `${rect.height}px`,
      left: `${rect.left}px`, top: `${rect.top}px`,
      transformOrigin: `${press.x - rect.left}px ${press.y - rect.top}px`,
    });
    document.body.append(item);
    channel?.postMessage({ id: ++dragId, html: item.outerHTML });
    resizePreview = true;
    itemRadius = parseFloat(getComputedStyle(item).borderTopLeftRadius) || 0;
    pageArea = sidebar.value?.closest(".browser-body")?.querySelector(".page-area") ?? null;
    state.value = { id, key, folder, source: row.closest(".tab-list"), index: 0, dragging: true };
    sidebar.value?.setPointerCapture(pointerId);
    document.addEventListener("wheel", wheel, { capture: true, passive: false });
    suppressClick = true;
    b.dragging = true;
  }

  function rowsIn(list: HTMLElement, key: string) {
    return [...list.children].filter((row): row is HTMLElement =>
      row instanceof HTMLElement && row.matches(":is(.tab-row, .pin-folder):not(.tab-leave-active)") && rowKey(row) !== key);
  }

  function hitTest() {
    return document.elementFromPoint(x, y);
  }

  function updateTarget(hit: Element | null) {
    const drag = state.value;
    if (!drag?.dragging) return;
    const overFavorites = !drag.folder && !!hit?.closest(".favorites") && !!sidebar.value?.contains(hit);
    const header = hit?.closest<HTMLElement>("[data-pin-folder-header]");
    const folderBounds = header?.getBoundingClientRect();
    const fraction = folderBounds ? (y - folderBounds.top) / folderBounds.height : 0;
    const intoFolder = !drag.folder && fraction > 0.25 && fraction < 0.75 ? header?.dataset.pinFolderHeader : undefined;
    const rootTarget = hit?.closest("[data-pin-root-target]")?.closest(".pinned-area")?.querySelector<HTMLElement>(".pinned-tabs");
    const list = drag.folder ? hit?.closest<HTMLElement>(".pinned-tabs") ?? rootTarget
      : intoFolder ? undefined : hit?.closest<HTMLElement>(".tab-list") ?? rootTarget;
    const target = list && !list.closest("[data-agent-pin-group]") && sidebar.value?.contains(list) ? list : undefined;
    // Use layout positions so moving neighbours cannot push the insertion point back and forth.
    const rows = target ? rowsIn(target, drag.key) : [];
    const top = target?.getBoundingClientRect().top ?? 0;
    const next = rows.findIndex((row) => y < top + row.offsetTop + row.offsetHeight / 2);
    const folderIndex = header ? rows.findIndex((row) => row.dataset.folderId === header.dataset.pinFolderHeader) : -1;
    const index = rootTarget ? 0 : folderIndex >= 0 ? folderIndex + Number(fraction >= 0.5) : next < 0 ? rows.length : next;
    if (drag.target !== target || drag.index !== index || drag.intoFolder !== intoFolder || drag.overFavorites !== overFavorites) {
      if (drag.target !== target || drag.overFavorites !== overFavorites) resizePreview = true;
      state.value = { ...drag, target, index, intoFolder, overFavorites };
      scheduleFrame();
    }

    if (!b.inPrivate && !drag.folder && hit?.closest(".browser-menu-trigger") && sidebar.value?.contains(hit)) menuOpen.value = true;

    const active = b.active;
    const canSplit = !drag.folder && active && active.id !== drag.id && active.bookmarkId !== drag.key && !b.spaceFormOpen && !b.peek;
    const bounds = sidebar.value?.getBoundingClientRect();
    const direction = b.settings.sidebarRight ? -1 : 1;
    const edge = b.settings.sidebarRight ? bounds?.left : bounds?.right;
    // Enter the page decisively from the sidebar. Once shown, keep the guide
    // until the pointer leaves the page so small adjustments near its edge are stable.
    const area = canSplit && pageArea?.contains(hit) && (
      b.tabSplitGuide || (edge !== undefined && (x - edge) * direction >= splitInset && (x - (pressed?.x ?? x)) * direction >= splitTravel)
    ) ? pageArea.getBoundingClientRect() : undefined;
    b.tabSplitGuide = area ? (x < area.left + area.width / 2 ? "left" : "right") : undefined;
  }

  function scheduleFrame() {
    if (!frame) frame = requestAnimationFrame(render);
  }

  function fitPreview(preview: HTMLElement, press: Press, drag: TabDrag) {
    resizePreview = false;
    if (drag.folder) return;
    const compact = !!drag.overFavorites;
    const tile = compact && sidebar.value?.querySelector(".favorites > :first-child");
    const list = drag.target ?? sidebar.value?.querySelector(".space-list .tab-list");
    const bounds = tile ? tile.getBoundingClientRect() : undefined;
    const width = bounds?.width ?? (drag.source ? origin.width : list?.getBoundingClientRect().width || origin.width);
    const height = bounds ? `${bounds.height}px` : drag.source ? `${origin.height}px` : "var(--row-height)";
    // Preserve the original grip in the source zone and center the other shape under the cursor.
    const centered = compact !== press.row.matches(".favorite-tile");
    preview.classList.toggle("tab-drag-favorite", compact);
    Object.assign(preview.style, {
      width: `${width}px`, height,
      left: `${centered ? press.x - width / 2 : origin.left}px`,
      top: centered ? `calc(${press.y}px - ${height} / 2)` : `${origin.top}px`,
      transformOrigin: centered ? `${width / 2}px calc(${height} / 2)` : `${press.x - origin.left}px ${press.y - origin.top}px`,
    });
  }

  function render(now: number) {
    frame = 0;
    if (!item || !pressed) return;
    if (resizePreview) fitPreview(item, pressed, state.value!);
    if (tilt && !tiltEnabled()) tilt = undefined;
    const rotation = tilt?.(x, y, now);
    if (rotation?.moving) scheduleFrame();
    const translate = `translate3d(${x - pressed.x}px, ${y - pressed.y}px, 0)`;
    item.style.transform = rotation?.angle ? `${translate} rotate(${rotation.angle}deg)` : translate;
    publishPreview(item);
    if (b.native && item.isConnected) {
      itemRadius = parseFloat(getComputedStyle(item).borderTopLeftRadius);
      if (item.getAnimations().length) scheduleFrame();
    }
    syncNativeRegions();

    const list = hitTest()?.closest<HTMLElement>(".space-list");
    if (!list || !sidebar.value?.contains(list)) { lastFrame = 0; return; }
    const { top, bottom } = list.getBoundingClientRect();
    const distance = Math.max(0, scrollEdge - (y - top)) || -Math.max(0, scrollEdge - (bottom - y));
    if (!distance) { lastFrame = 0; return; }

    const elapsed = lastFrame ? Math.min(32, now - lastFrame) : 16;
    lastFrame = now;
    const before = list.scrollTop;
    list.scrollTop -= Math.sign(distance) * Math.max(1, elapsed * maxScrollSpeed * Math.abs(distance) / scrollEdge / 1000);
    if (list.scrollTop === before) { lastFrame = 0; return; }
    updateTarget(hitTest());
    scheduleFrame();
  }

  function move(event: PointerEvent) {
    if (!pressed || event.pointerId !== pressed.pointerId) return;
    if (!(event.buttons & 1)) { reset(); return; }
    x = event.clientX;
    y = event.clientY;
    if (!item) {
      if (Math.hypot(x - pressed.x, y - pressed.y) < dragThreshold) return;
      if (!pressed.row.isConnected) { reset(); return; }
      start(pressed);
    }
    updateTarget(hitTest());
    scheduleFrame();
  }

  function commitList(drag: TabDrag, target: HTMLElement) {
    const rows = rowsIn(target, drag.key);
    const anchor = rows[drag.index] || rows.at(-1);
    const after = drag.index >= rows.length;
    state.value = { ...drag, dragging: false };
    stopTracking();
    // The local order stays in place until the native host acknowledges it.
    resetTimer = setTimeout(reset, 600);
    if (target.matches(".pinned-tabs, .pin-folder-tabs")) {
      b.send({ type: "pinPlace", id: drag.id, before: anchor && rowKey(anchor), after,
        folderId: target.dataset.pinFolderList, spaceId: target.closest<HTMLElement>(".space-list")?.dataset.spaceId || b.state.activeSpace });
    } else if (anchor?.dataset.tabId) {
      b.send({ type: "reorder", id: drag.id, before: anchor.dataset.tabId, after });
    } else if (savedPage(b.state, drag.id)) {
      b.send({ type: "bookmarkUnpin", id: drag.id, spaceId: b.state.activeSpace });
    } else {
      void nextTick(reset);
    }
  }

  function publishPreview(preview: HTMLElement) {
    channel?.postMessage({ id: dragId, style: preview.style.cssText, classes: preview.className });
  }

  function settleList(drag: TabDrag, target: HTMLElement) {
    // Suppress moves from the last pointer update and finish any already in flight.
    committing.value = drag;
    for (const list of new Set([drag.source, target])) {
      if (!list) continue;
      for (const row of list.querySelectorAll(":scope > .tab-move")) {
        for (const animation of row.getAnimations()) {
          if (animation instanceof CSSTransition && animation.transitionProperty === "transform") animation.finish();
        }
      }
    }
    const preview = item!;
    const grip = pressed!;
    if (!b.animationOn("tabDrop") || b.settings.reduceMotion || reducedMotion.matches) {
      commitList(drag, target);
      return;
    }
    cancelAnimationFrame(frame);
    frame = 0;
    pressed = undefined;
    document.removeEventListener("wheel", wheel, true);
    if (resizePreview) fitPreview(preview, grip, drag);
    const finish = () => {
      finishDrop = undefined;
      commitList(drag, target);
    };
    finishDrop = finish;
    // Wait for the final insertion slot, ignoring TransitionGroup's moving transforms.
    void nextTick(() => {
      if (finishDrop !== finish) return;
      const slot = target.querySelector<HTMLElement>(":scope > :is(.tab-drag-source, .tab-drag-gap, .pin-folder-drag-source)");
      if (!slot) { finish(); return; }
      const bounds = target.getBoundingClientRect();
      const dx = bounds.left + target.clientLeft + slot.offsetLeft - parseFloat(preview.style.left);
      const dy = bounds.top + target.clientTop + slot.offsetTop - (drag.source ? origin.top : grip.y - slot.offsetHeight / 2);
      const angle = Math.asin(new DOMMatrix(preview.style.transform || undefined).b);
      const offsetX = x - grip.x - dx;
      const offsetY = y - grip.y - dy;
      if (Math.hypot(offsetX, offsetY) < 0.5 && !angle && drag.source === target) { finish(); return; }
      preview.style.width = `${slot.offsetWidth}px`;
      const start = performance.now();
      function settle(now: number) {
        const t = Math.max(0, (now - start) / 180);
        if (t >= 1) { finish(); return; }
        const remaining = (1 - t) ** 3;
        const tx = dx + offsetX * remaining;
        const ty = dy + offsetY * remaining;
        preview.style.transform = `translate3d(${tx}px, ${ty}px, 0) rotate(${angle * remaining}rad)`;
        publishPreview(preview);
        if (preview.isConnected) syncNativeRegions();
        frame = requestAnimationFrame(settle);
      }
      settle(start);
    });
  }

  function release(event: PointerEvent) {
    if (!pressed || event.pointerId !== pressed.pointerId || event.button !== 0) return;
    if (!item) { pressed = undefined; return; }
    x = event.clientX;
    y = event.clientY;
    const hit = hitTest();
    updateTarget(hit);
    const drag = state.value!;
    if (drag.target) { settleList(drag, drag.target); return; }

    if (drag.intoFolder) {
      reset();
      b.send({ type: "pinPlace", id: drag.id, spaceId: b.state.activeSpace, folderId: drag.intoFolder });
      return;
    }

    const space = hit?.closest<HTMLElement>("[data-tab-drop-space]")?.dataset.tabDropSpace;
    const favorites = hit?.closest(".favorites");
    const favorite = hit?.closest<HTMLElement>(".favorite-tile")?.dataset.bookmarkId;
    const side = b.tabSplitGuide;
    const active = side && b.active;
    reset();
    if (drag.folder) return;
    if (space) {
      b.send({ type: "move", id: drag.id, spaceId: space });
    } else if (favorites && sidebar.value?.contains(favorites) && drag.id !== favorite) {
      b.send({ type: "favoriteTab", id: drag.id, before: favorite });
    } else if (active) {
      // Restore the live page region before the host captures its split entrance.
      const [id, other] = side === "left" ? [drag.id, active.id] : [active.id, drag.id];
      void nextTick(() => b.send({ type: "split", id, other }));
    }
  }

  function wheel(event: WheelEvent) {
    if (!pressed || !item || !event.deltaY || event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return;
    const list = hitTest()?.closest<HTMLElement>(".space-list, .favorites");
    if (!list || !sidebar.value?.contains(list)) return;
    event.preventDefault();
    const unit = event.deltaMode === WheelEvent.DOM_DELTA_LINE ? 16 :
      event.deltaMode === WheelEvent.DOM_DELTA_PAGE ? list.clientHeight : 1;
    list.scrollTop += event.deltaY * unit;
    updateTarget(hitTest());
  }

  function scrolled(event: Event) {
    if (pressed && item && event.target instanceof Node && sidebar.value?.contains(event.target)) {
      updateTarget(hitTest());
      scheduleFrame();
    }
  }

  function cancel(event: PointerEvent) { if (event.pointerId === pressed?.pointerId) reset(); }
  function captureLost(event: PointerEvent) { if (event.target === sidebar.value) cancel(event); }
  function escape(event: KeyboardEvent) {
    if (event.key !== "Escape" || !item) return;
    event.preventDefault();
    event.stopPropagation();
    reset();
  }
  function allowClick() { suppressClick = false; }
  function click(event: MouseEvent) {
    if (!suppressClick || !event.detail) return;
    allowClick();
    event.preventDefault();
    event.stopPropagation();
  }
  function visibilityChanged() { if (document.hidden) reset(); }
  watch([() => b.state.tabs, () => b.state.pins, () => b.state.pinLayouts], () => {
    // Same-list reorders are acknowledged by TabList once the order matches.
    const drop = state.value;
    if (drop?.dragging === false && drop.source !== drop.target) reset();
  });
  watch([() => b.state.activeSpace, () => b.state.sidebarCollapsed, () => b.spaceFormOpen, () => b.agentActiveTab], reset);
  onMounted(() => {
    document.addEventListener("pointerdown", allowClick, true);
    document.addEventListener("pointermove", move);
    document.addEventListener("pointerup", release);
    document.addEventListener("pointercancel", cancel);
    document.addEventListener("scroll", scrolled, true);
    document.addEventListener("keydown", escape, true);
    document.addEventListener("click", click, true);
    document.addEventListener("visibilitychange", visibilityChanged);
    window.addEventListener("blur", reset);
  });
  onBeforeUnmount(() => {
    reset();
    channel?.close();
    document.removeEventListener("pointerdown", allowClick, true);
    document.removeEventListener("pointermove", move);
    document.removeEventListener("pointerup", release);
    document.removeEventListener("pointercancel", cancel);
    document.removeEventListener("scroll", scrolled, true);
    document.removeEventListener("keydown", escape, true);
    document.removeEventListener("click", click, true);
    document.removeEventListener("visibilitychange", visibilityChanged);
    window.removeEventListener("blur", reset);
  });
  provide(tabDragKey, { state, committing, menuOpen, acknowledgeReorder: reset });
  return { press, captureLost };
}
