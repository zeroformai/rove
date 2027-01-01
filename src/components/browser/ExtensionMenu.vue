<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { CHROME_STORE_URL, MAX_PINNED_EXTENSIONS, type ExtensionItem } from "../../lib/extensions";
import { useBrowser } from "../../stores/browser";
import Icon from "../common/Icon.vue";
import ExtensionIcon from "./ExtensionIcon.vue";
import ContextMenuSurface from "./ContextMenuSurface.vue";

const b = useBrowser();
const selected = ref<ExtensionItem>();
const panel = ref<HTMLElement>();
const content = ref<HTMLElement>();
const contextSurface = ref<InstanceType<typeof ContextMenuSurface>>();
const context = ref<{ id: string; anchor: { x: number; y: number }; trigger: HTMLElement }>();
const contextItem = computed(() => b.extensions.items?.find(item => item.id === context.value?.id));
const openMenu = computed(() => Boolean(b.extensionMenuAnchor && !b.extensions.popup && !b.quitOpen));
const anchor = ref(b.extensionMenuAnchor);
const viewport = ref({ width: innerWidth, height: innerHeight });
const reducedMotion = matchMedia("(prefers-reduced-motion: reduce)");
const entering = ref(false);
const revealingPage = ref(false);
let pagePresented = false;
let pageAnimation: Animation | undefined;
const position = computed(() => {
  const trigger = anchor.value;
  const margin = 10;
  const pageSize = b.extensionView?.size;
  const showingPage = selected.value && b.extensionView?.phase === "ready";
  const panelWidth = showingPage ? Math.max(176, pageSize?.[0] ?? 458) : 344;
  const panelHeight = showingPage ? Math.max((pageSize?.[1] ?? 470) + 42, 86) : 144;
  const width = Math.max(0, Math.min(panelWidth, viewport.value.width - margin * 2));
  const top = Math.max(32, Math.min((trigger?.y ?? 24) + (trigger?.height ?? 0) + 4, viewport.value.height / 3));
  const right = trigger ? trigger.x + trigger.width : viewport.value.width - margin;
  const left = Math.max(margin, Math.min(right, viewport.value.width - margin) - width);
  return {
    width: width + "px",
    left: left + "px",
    top: top + "px",
    height: selected.value ? panelHeight + "px" : undefined,
    maxHeight: Math.max(0, viewport.value.height - top - margin) + "px",
  };
});

function bounds() {
  const shell = panel.value;
  const slot = content.value;
  if (!shell || !slot || !slot.clientWidth || !slot.clientHeight) return;
  // Match the native child WebView's bottom corners to the menu.
  const radius = parseFloat(getComputedStyle(shell).borderBottomLeftRadius);
  return {
    x: shell.offsetLeft + slot.offsetLeft,
    y: shell.offsetTop + slot.offsetTop,
    width: slot.clientWidth,
    height: slot.clientHeight,
    corners: [0, 0, radius, radius],
  };
}

async function open(item: ExtensionItem) {
  if (!openMenu.value || !item.enabled || !item.hasPage || selected.value) return;
  b.extensionView = undefined;
  selected.value = item;
  await nextTick();
  const rect = bounds();
  if (rect && b.extensionMenuAnchor && selected.value === item) {
    b.send({ type: "extensionViewOpen", id: item.id, rect });
  } else if (selected.value === item) {
    selected.value = undefined;
  }
}

function resize() {
  viewport.value = { width: innerWidth, height: innerHeight };
}

function syncPageBounds() {
  if (!openMenu.value || entering.value || revealingPage.value || b.extensionView?.phase !== "ready") return;
  const rect = bounds();
  if (rect) b.send({ type: "extensionViewBounds", rect });
}

function finishEnter() {
  entering.value = false;
  animatePage();
}

function animatePage() {
  const card = panel.value;
  if (!openMenu.value || entering.value || pagePresented || b.extensionView?.phase !== "ready" || !card) return;
  pagePresented = true;
  if (b.settings.reduceMotion || !b.animationOn("extensionPage") || reducedMotion.matches) {
    syncPageBounds();
    return;
  }
  const animation = card.animate(
    [{ opacity: .8 }, { opacity: 1 }],
    { duration: 100, easing: "ease-out" },
  );
  revealingPage.value = true;
  pageAnimation = animation;
  animation.onfinish = () => {
    if (pageAnimation !== animation) return;
    pageAnimation = undefined;
    revealingPage.value = false;
    syncPageBounds();
  };
}

function cancelPageAnimation() {
  pagePresented = false;
  revealingPage.value = false;
  pageAnimation?.cancel();
  pageAnimation = undefined;
}

function beginLeave(layer: Element) {
  (layer as HTMLElement).inert = true;
  closeContext();
  entering.value = false;
  cancelPageAnimation();
}

watch(position, () => {
  if (pagePresented) syncPageBounds();
  else animatePage();
}, { flush: "post" });

function finishPageAnimation() {
  if (b.settings.reduceMotion || !b.animationOn("extensionPage") || reducedMotion.matches) pageAnimation?.finish();
}
watch(() => b.settings.reduceMotion || !b.animationOn("extensionPage"), finishPageAnimation);

watch(() => openMenu.value ? b.extensionMenuAnchor : undefined, (request, previous) => {
  if (!request) return;
  anchor.value = request;
  if (previous && previous.tabId === request.tabId && previous.extensionId === request.extensionId) return;
  closeContext();
  cancelPageAnimation();
  selected.value = undefined;
  b.extensionView = undefined;
  if (request.extensionId) {
    const item = b.pinnedExtensions.find(item => item.id === request.extensionId);
    if (item) void open(item);
  } else {
    b.send({ type: "extensionsList" });
  }
}, { immediate: true });

function close() {
  closeContext();
  b.extensionMenuAnchor = undefined;
}

async function back() {
  cancelPageAnimation();
  b.send({ type: "extensionViewClose" });
  selected.value = undefined;
  b.extensionView = undefined;
  await nextTick();
  panel.value?.focus();
}

function unavailable(item: ExtensionItem) {
  if (!item.enabled) return b.t("已停用");
  return item.hasPage ? "" : b.t("此扩展没有可打开的页面");
}

function tileLabel(item: ExtensionItem) {
  const reason = unavailable(item);
  return reason ? item.name + " · " + reason : item.name;
}

const pinLimitReached = computed(() => (b.state.extensionPins?.length ?? 0) >= MAX_PINNED_EXTENSIONS);

function isPinned(item: ExtensionItem) {
  return b.state.extensionPins?.includes(item.id) ?? false;
}

function pinTitle(item: ExtensionItem) {
  if (isPinned(item)) return b.t("取消固定");
  return pinLimitReached.value ? b.t("最多固定 4 个扩展") : b.t("固定到工具栏");
}

function closeContext(restoreFocus = false) {
  const trigger = context.value?.trigger;
  context.value = undefined;
  if (restoreFocus) trigger?.focus();
}

function contextButtons() {
  return [...(contextSurface.value?.panel?.querySelectorAll<HTMLButtonElement>(
    'button[role="menuitem"]:not(:disabled)',
  ) ?? [])];
}

async function openContext(item: ExtensionItem, trigger: HTMLElement, point?: { x: number; y: number }) {
  const rect = trigger.getBoundingClientRect();
  context.value = { id: item.id, trigger, anchor: point ?? { x: rect.left, y: rect.bottom } };
  await nextTick();
  contextButtons()[0]?.focus();
}

function rightClick(item: ExtensionItem, event: MouseEvent) {
  const trigger = (event.currentTarget as HTMLElement).querySelector<HTMLButtonElement>(".extension-menu-tile");
  if (trigger) void openContext(item, trigger, { x: event.clientX, y: event.clientY });
}

function tileKey(item: ExtensionItem, event: KeyboardEvent) {
  if (event.key !== "ContextMenu" && !(event.shiftKey && event.key === "F10")) return;
  event.preventDefault();
  event.stopPropagation();
  void openContext(item, event.currentTarget as HTMLElement);
}

function contextKey(event: KeyboardEvent) {
  if (event.key === "Tab") {
    event.preventDefault();
    closeContext(true);
    return;
  }
  if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key)) return;
  event.preventDefault();
  const buttons = contextButtons();
  if (!buttons.length) return;
  const current = buttons.findIndex(button => button === document.activeElement);
  const index = event.key === "Home" ? 0 : event.key === "End" ? buttons.length - 1
    : (current + (event.key === "ArrowDown" ? 1 : -1) + buttons.length) % buttons.length;
  buttons[index]?.focus();
}

function contextAct(action: "pin" | "toggle" | "remove") {
  const item = contextItem.value;
  if (!item || b.extensions.busy || b.extensions.popup) return;
  if (action === "pin") {
    if (!isPinned(item) && (!item.enabled || pinLimitReached.value)) return;
    closeContext(true);
    b.send({ type: "extensionPin", id: item.id, pinned: !isPinned(item) });
  } else {
    close();
    if (action === "toggle") b.send({ type: "extensionsEnable", id: item.id, enabled: !item.enabled });
    else b.send({ type: "extensionsRequestRemoval", id: item.id });
  }
}

onMounted(() => {
  window.addEventListener("resize", resize);
  reducedMotion.addEventListener("change", finishPageAnimation);
});
onBeforeUnmount(() => {
  cancelPageAnimation();
  window.removeEventListener("resize", resize);
  reducedMotion.removeEventListener("change", finishPageAnimation);
});
</script>

<template>
  <Transition name="toolbar-menu" :css="b.animationOn('extensions')" @before-enter="entering = true" @after-enter="finishEnter" @before-leave="beginLeave">
  <div v-if="openMenu" class="extension-menu-layer" @click.self="context ? closeContext(true) : close()"
    @contextmenu.self.prevent="closeContext(true)" @keydown.esc.stop.prevent="context ? closeContext(true) : close()">
    <section ref="panel" class="extension-menu-panel toolbar-menu" :style="position" @pointerdown="closeContext()"
      role="dialog" :aria-label="selected?.name ?? b.t('扩展')" tabindex="-1">
      <header class="extension-menu-header">
        <button v-if="selected && !anchor?.extensionId" type="button" class="icon-button" :aria-label="b.t('返回')" @click="back">
          <Icon name="back" :size="15" />
        </button>
        <h2>{{ selected?.name ?? b.t('扩展') }}</h2>
        <button v-if="!selected" type="button" class="extension-manage" @click="close(); b.openSettings('extensions')">
          {{ b.t('管理') }}
        </button>
        <button v-else type="button" class="icon-button" :aria-label="b.t('关闭')" @click="close">
          <Icon name="close" :size="15" />
        </button>
      </header>
      <div v-if="selected" ref="content" class="extension-menu-content">
        <p v-if="b.extensionView?.phase === 'error'" role="alert">
          {{ b.t('无法打开扩展页面') }}<small v-if="b.extensionView.message">{{ b.message(b.extensionView.message) }}</small>
        </p>
        <p v-else-if="entering || revealingPage || b.extensionView?.phase !== 'ready'" role="status">{{ b.t('正在打开扩展…') }}</p>
      </div>
      <div v-else class="extension-menu-list">
        <p v-if="b.extensions.error" role="alert">{{ b.message(b.extensions.error) }}</p>
        <p v-else-if="!b.extensions.items" role="status">{{ b.t('正在处理扩展…') }}</p>
        <p v-else-if="!b.extensions.items.length">{{ b.t('还没有安装扩展。') }}</p>
        <div class="extension-menu-grid">
          <div v-for="item in b.extensions.items" :key="item.id" class="extension-menu-item" @contextmenu.prevent.stop="rightClick(item, $event)">
            <button type="button" class="extension-menu-tile"
              :aria-disabled="!item.enabled || !item.hasPage" :aria-label="tileLabel(item)"
              :data-tooltip="tileLabel(item)" @click="open(item)" @keydown="tileKey(item, $event)">
              <ExtensionIcon :src="item.icon" />
              <span>{{ item.name }}</span>
            </button>
            <button v-if="isPinned(item) || item.enabled" type="button" class="icon-button extension-pin"
              :aria-label="b.t('固定扩展 {name}', { name: item.name })" :aria-pressed="isPinned(item)"
              :data-tooltip="pinTitle(item)" :disabled="b.extensions.busy || (!isPinned(item) && pinLimitReached)"
              @click="b.send({ type: 'extensionPin', id: item.id, pinned: !isPinned(item) })">
              <Icon name="pin" :size="12" />
            </button>
          </div>
          <button type="button" class="extension-menu-tile" :aria-label="b.t('浏览商店')" :data-tooltip="b.t('浏览商店')"
            @click="close(); b.send({ type: 'new', url: CHROME_STORE_URL })">
            <Icon name="plus" :size="23" />
            <span>{{ b.t('浏览商店') }}</span>
          </button>
        </div>
      </div>
    </section>
    <ContextMenuSurface v-if="context && contextItem" ref="contextSurface" class="extension-item-context"
      :anchor="context.anchor" role="menu" :aria-label="contextItem.name" tabindex="-1" @keydown="contextKey"
      @contextmenu.prevent>
      <button type="button" role="menuitem" tabindex="-1"
        :disabled="b.extensions.busy || (!isPinned(contextItem) && (!contextItem.enabled || pinLimitReached))"
        :data-tooltip="pinTitle(contextItem)" @click="contextAct('pin')">
        <Icon name="pin" :size="15" />
        {{ b.t(isPinned(contextItem) ? '取消固定' : '固定到工具栏') }}
      </button>
      <button type="button" role="menuitem" tabindex="-1" :disabled="b.extensions.busy" @click="contextAct('toggle')">
        <Icon :name="contextItem.enabled ? 'close' : 'check'" :size="15" />
        {{ b.t(contextItem.enabled ? '停用扩展' : '启用扩展') }}
      </button>
      <hr />
      <button type="button" role="menuitem" tabindex="-1" :disabled="b.extensions.busy" @click="contextAct('remove')">
        <Icon name="trash" :size="15" />{{ b.t('卸载…') }}
      </button>
    </ContextMenuSurface>
  </div>
  </Transition>
</template>

<style scoped>
.extension-menu-layer { position: fixed; inset: 0; z-index: 85; }
.extension-menu-layer.toolbar-menu-leave-active { z-index: 0; pointer-events: none; }
.extension-menu-panel {
  position: absolute;
  display: flex;
  flex-direction: column;
  overflow: hidden;
  color: var(--ink);
}
.extension-menu-panel:focus { outline: none; }
.extension-menu-header {
  display: flex;
  flex: none;
  align-items: center;
  gap: 8px;
  min-height: 42px;
  padding: 5px 10px 5px 14px;
}
.extension-menu-header h2 {
  flex: 1;
  min-width: 0;
  margin: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 15px;
  font-weight: 650;
}
.extension-manage { padding: 5px 7px; border-radius: 6px; color: var(--accent); font-size: 12px; }
.extension-manage:hover { background: var(--chosen); }
.extension-menu-list { min-height: 0; overflow: auto; padding: 2px 12px 12px; }
.extension-menu-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(76px, 1fr)); gap: 8px; }
.extension-menu-item { position: relative; min-width: 0; }
.extension-menu-item > .extension-menu-tile { width: 100%; }
.extension-menu-item:has(.extension-pin) > .extension-menu-tile { padding-top: 11px; }
.extension-pin {
  position: absolute;
  inset: 3px 3px auto auto;
  width: 20px;
  height: 20px;
  color: var(--quiet);
}
.extension-pin[aria-pressed="true"] { color: var(--accent); background: var(--chosen); }
.extension-menu-tile {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  min-width: 0;
  min-height: 64px;
  gap: 4px;
  padding: 6px;
  border-radius: 8px;
  background: color-mix(in srgb, var(--ink) 4%, var(--panel));
}
.extension-menu-tile:hover { background: var(--chosen); }
.extension-menu-tile[aria-disabled="true"] { color: var(--quiet); opacity: .62; cursor: default; }
.extension-menu-tile > span:last-child { max-width: 100%; overflow: hidden; white-space: nowrap; text-overflow: ellipsis; font-size: 11px; }
.extension-menu-content {
  position: relative;
  display: grid;
  flex: 1;
  place-items: center;
  min-height: 0;
  overflow: auto;
}
.extension-menu-list p, .extension-menu-content p { margin: 12px; color: var(--quiet); font-size: 13px; overflow-wrap: anywhere; }
.extension-menu-content small { display: block; margin-top: 4px; }
</style>
