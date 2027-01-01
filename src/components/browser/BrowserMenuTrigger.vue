<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref, watch } from "vue";
import { useBrowser } from "../../stores/browser";
import BrowserMenu from "./BrowserMenu.vue";
import Icon from "../common/Icon.vue";
import { useTabDrag } from "../../lib/tab-drag";

const b = useBrowser();
const trigger = ref<HTMLButtonElement>();
// Keep the drag source and drop targets in the shell WebView on Windows.
const dragMenuOpen = useTabDrag()?.menuOpen;

function syncAnchor() {
  const rect = trigger.value?.getBoundingClientRect();
  if (!rect) return;
  const { x, y, width, height } = rect;
  const anchor = b.browserMenuAnchor;
  if (anchor && x === anchor.x && y === anchor.y && width === anchor.width && height === anchor.height) return;
  b.browserMenuAnchor = { x, y, width, height };
}
function toggleMenu() {
  if (b.browserMenuOpen) { b.browserMenuOpen = false; return; }
  syncAnchor();
  b.commandOpen = false;
  b.settingsOpen = false;
  b.deskOpen = false;
  b.contextMenu = undefined;
  b.closeSpaceEditor();
  b.closeDownloads();
  b.browserMenuOpen = true;
}
let observer: ResizeObserver;
watch(() => dragMenuOpen?.value, (open) => { if (open) syncAnchor(); });
watch(() => [b.downloadsOpen, b.state.sidebarCollapsed, b.state.sidebarWidth, b.settings.sidebarRight], syncAnchor, { flush: "post" });
onMounted(() => {
  observer = new ResizeObserver(syncAnchor);
  if (trigger.value) observer.observe(trigger.value);
  window.addEventListener("resize", syncAnchor);
  syncAnchor();
});
onBeforeUnmount(() => {
  observer?.disconnect();
  window.removeEventListener("resize", syncAnchor);
});
</script>

<template>
  <button
    ref="trigger"
    class="icon-button sidebar-action browser-menu-trigger"
    data-window-control
    :class="{ active: b.browserMenuOpen || dragMenuOpen || b.downloadsOpen || b.activeDownloads }"
    :data-tooltip="b.activeDownloads ? b.t('浏览器菜单 · {count} 个下载进行中', { count: b.activeDownloads }) : b.t('浏览器菜单')"
    :aria-label="b.t('浏览器菜单')"
    :aria-description="b.activeDownloads ? b.t('{count} 个下载进行中', { count: b.activeDownloads }) : undefined"
    aria-haspopup="menu"
    :aria-expanded="b.browserMenuOpen || dragMenuOpen"
    :aria-controls="dragMenuOpen ? 'browser-menu-drop-targets' : 'browser-menu'"
    @click="toggleMenu"
    @keydown.down.prevent="!b.browserMenuOpen && toggleMenu()"
  >
    <span class="app-logo" aria-hidden="true" />
    <Icon v-if="b.settings.horizontalTabs" name="chevronDown" :size="14" />
    <span v-else-if="!b.splitPartner" class="app-name">Rove</span>
    <span v-if="b.activeDownloads" class="downloads-badge" aria-hidden="true">{{ b.activeDownloads }}</span>
  </button>
  <BrowserMenu v-if="!b.inPrivate" drop-targets-only :drop-menu-open="dragMenuOpen" />
</template>

<style scoped>
.browser-menu-trigger { position: relative; app-region: no-drag; }
.browser-menu-trigger.active { background: var(--selected); }
.browser-menu-trigger:is(:hover, :focus-visible, .active) { color: var(--quiet); }
</style>
