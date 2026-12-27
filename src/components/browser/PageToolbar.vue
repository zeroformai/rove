<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from "vue";
import { displayFilePath, isHistoryUrl } from "../../lib/address";
import { isSettingsUrl } from "../../lib/settings";
import type { Tab } from "../../lib/types";
import { useBrowser } from "../../stores/browser";
import Icon from "../common/Icon.vue";

const props = defineProps<{ pane?: Tab }>();
const b = useBrowser();
const tab = computed(() => props.pane ?? b.active);
const id = computed(() => tab.value?.id);
const web = computed(() => {
  const url = tab.value?.url;
  if (!url || !/^https?:\/\//i.test(url)) return;
  try { return new URL(url); } catch { return; }
});
const suffix = computed(() => {
  const url = web.value;
  if (!url) return "";
  const path = url.pathname + url.search + url.hash;
  return path === "/" ? "" : path;
});
const address = computed(() => isSettingsUrl(tab.value?.url) ? b.t("设置")
  : isHistoryUrl(tab.value?.url) ? b.t("历史记录")
  : tab.value?.url.startsWith("chrome-extension:") ? tab.value.title || b.t("扩展")
  : displayFilePath(tab.value?.url) || web.value?.host.replace(/^www\./, "") || b.t(props.pane ? "新标签页" : "搜索或输入地址"));
const pageTitle = computed(() => {
  const title = tab.value?.title.trim();
  const url = web.value;
  if (!url || !title || title === tab.value?.url || title === url.href) return "";
  // While loading, the host may use the domain itself as a placeholder title.
  return [address.value, url.host, url.hostname.replace(/^www\./, "")].includes(title) ? "" : title;
});
const sidebarLabel = computed(() => b.t(b.state.sidebarCollapsed ? "展开侧栏" : "收起侧栏"));
const pinLabel = computed(() => b.t(tab.value?.pinned ? "取消固定" : "固定标签页"));

const copied = ref(false);
let pendingCopy: string | undefined;
let copyTimer: ReturnType<typeof setTimeout> | undefined;

function resetCopy() {
  pendingCopy = undefined;
  clearTimeout(copyTimer);
  copied.value = false;
}
watch([id, () => tab.value?.url], resetCopy);
onBeforeUnmount(resetCopy);

function finishCopy(requestId: string, ok: boolean) {
  if (requestId !== pendingCopy) return;
  pendingCopy = undefined;
  clearTimeout(copyTimer);
  copied.value = ok;
  // Repeated clicks extend the confirmation without replaying the entrance.
  if (ok) copyTimer = setTimeout(() => { copied.value = false; }, 1650);
}
watch(() => b.copyResult, result => {
  if (result) finishCopy(result.requestId, result.ok);
});

async function copyLink() {
  const url = tab.value?.url;
  if (!url || !web.value) return;
  const requestId = crypto.randomUUID();
  pendingCopy = requestId;
  if (b.native) {
    b.send({ type: "copyText", text: url, requestId });
    return;
  }
  try {
    await navigator.clipboard.writeText(url);
    finishCopy(requestId, true);
  } catch {
    if (requestId === pendingCopy) b.notify(b.t("无法复制链接"));
    finishCopy(requestId, false);
  }
}

function showTabMenu(event: MouseEvent) {
  const button = (event.currentTarget as HTMLElement).getBoundingClientRect();
  b.contextMenu = { x: button.left, y: button.bottom + 4, tab: tab.value };
}

const extensionsOpen = computed(() => Boolean(
  b.extensionMenuAnchor && !b.extensionMenuAnchor.extensionId && b.extensionMenuAnchor.tabId === id.value,
));
const extensionTrigger = ref<HTMLButtonElement>();
watch(() => b.pinnedExtensions.length, () => {
  if (extensionsOpen.value && extensionTrigger.value) b.placeExtensionMenu(extensionTrigger.value, id.value);
}, { flush: "post" });

const reducedMotion = matchMedia("(prefers-reduced-motion: reduce)");
const systemReduced = ref(reducedMotion.matches);
function syncMotion() { systemReduced.value = reducedMotion.matches; }
reducedMotion.addEventListener("change", syncMotion);
onBeforeUnmount(() => reducedMotion.removeEventListener("change", syncMotion));
const calm = computed(() => systemReduced.value || b.settings.reduceMotion);
const reloadIcon = ref<SVGSVGElement>();

watch([reloadIcon, () => !!tab.value?.loading, () => calm.value || !b.animationOn("reload")], ([svg, loading, reduced], [, wasLoading]) => {
  if (!svg) return;
  const arc = svg.querySelector("circle")!;
  const animations = [...svg.getAnimations(), ...arc.getAnimations()];
  if (reduced || (!loading && !wasLoading)) {
    animations.forEach(animation => animation.cancel());
    return;
  }

  // Sample before cancelling so another reload can interrupt the return motion.
  const matrix = new DOMMatrix(getComputedStyle(svg).transform);
  const angle = Math.atan2(matrix.b, matrix.a) * 180 / Math.PI;
  const length = parseFloat(getComputedStyle(arc).strokeDasharray);
  animations.forEach(animation => animation.cancel());
  const rotate = (degrees: number) => `rotate(${degrees}deg)`;
  // Center the dash at 47.26% so the resting tip lands at (12, 5).
  const dash = (size: number) => ({
    strokeDasharray: `${size}px ${100 - size}px`,
    strokeDashoffset: `${size / 2 - 47.26}px`,
  });
  if (loading) {
    svg.animate({ transform: [rotate(angle), rotate(angle + 360)] }, { duration: 460, iterations: Infinity });
    arc.animate([dash(length), dash(12)], { duration: 360, easing: "ease-in-out" });
    arc.animate([dash(12), dash(78)], {
      delay: 360, duration: 360, direction: "alternate", iterations: Infinity, easing: "ease-in-out",
    });
  } else {
    const target = angle < -45 ? 0 : 360;
    const duration = 145 + (target - angle) * .85;
    const growAt = duration * .68;
    svg.style.setProperty("--arrow-delay", `${growAt}ms`);
    svg.animate({ transform: [rotate(angle), rotate(target)] }, {
      duration, easing: "cubic-bezier(.25,.32,.45,1)",
    });
    arc.animate([dash(length), dash(85)], { duration: growAt, easing: "ease-out" });
  }
});

function pressIcon(event: MouseEvent) {
  if (calm.value || !b.animationOn("navigation")) return;
  const button = (event.target as Element).closest<HTMLButtonElement>("button.icon-button");
  const icon = button?.firstElementChild;
  if (!button || !icon || button.classList.contains("sidebar-focus-toggle")) return;
  for (const animation of [...button.getAnimations(), ...icon.getAnimations()]) animation.cancel();
  button.animate([{ backgroundColor: "var(--navigation-press)" }, {}], {
    duration: 260, easing: "ease-out",
  });
  const direction = icon.classList.contains("navigation-back") ? -1 : 1;
  const pressed = icon.classList.contains("navigation-arrow")
    ? `translateX(${direction * 2.5}px) scale(.8)`
    : "scale(.72)";
  icon.animate([
    { transform: "none", easing: "ease-out" },
    { transform: pressed, offset: .22, easing: "cubic-bezier(.2, .8, .25, 1)" },
    { transform: "none" },
  ], { duration: 240 });
}
</script>

<template>
  <div :class="pane ? 'pane-header' : 'browser-toolbar'" :data-window-drag="pane ? '' : undefined"
    @click.capture="pressIcon">
    <nav class="browser-navigation" :aria-label="b.t('网页导航')" data-window-control>
      <button v-if="!pane || pane.id === b.active?.id" class="icon-button sidebar-focus-toggle"
        :aria-label="b.t('完全收起或展开侧栏')" :aria-expanded="!b.state.sidebarCollapsed"
        :title="b.shortcutTitle(sidebarLabel, 'sidebarFocus')" @click="b.send({ type: 'sidebarFocus' })">
        <Icon name="sidebar" :size="20" />
      </button>
      <button class="icon-button" :title="b.shortcutTitle(b.t('后退'), 'back')" :aria-label="b.t('后退')" @click="b.send({ type: 'back', id: pane?.id })">
        <Icon name="arrowLeft" class="navigation-arrow navigation-back" :size="20" />
      </button>
      <button class="icon-button" :title="b.shortcutTitle(b.t('前进'), 'forward')" :aria-label="b.t('前进')" @click="b.send({ type: 'forward', id: pane?.id })">
        <Icon name="arrow" class="navigation-arrow navigation-forward" :size="20" />
      </button>
      <button class="icon-button" :title="b.shortcutTitle(b.t('刷新'), 'reload')" :aria-label="b.t('刷新')"
        :aria-busy="tab?.loading || undefined" @click="b.send({ type: 'reload', id: pane?.id })">
        <span class="navigation-reload-icons" aria-hidden="true">
          <svg ref="reloadIcon" class="navigation-reload" width="20" height="20" viewBox="0 0 16 16"
            fill="none" stroke="currentColor" stroke-width="1.1" stroke-linecap="round">
            <circle cx="8" cy="8" r="5" pathLength="100" stroke-dasharray="85 15" stroke-dashoffset="-4.76" />
            <path d="M12 5V1.5 M12 5H8.5" pathLength="2" stroke-dasharray="1 1" />
          </svg>
        </span>
      </button>
    </nav>
    <div class="address-bar" data-window-control>
      <button class="address-field" :aria-label="b.t('搜索或输入地址')"
        :title="pane ? address : b.shortcutTitle(b.t('搜索或输入地址'), 'address')" @click="b.openCommand('edit', pane?.id)">
        <span :key="id" class="address-loading" :class="{ 'is-loading': tab?.loading }" aria-hidden="true" />
        <Transition :key="id + '|' + tab?.url" name="address-swap" :css="!calm && b.animationOn('toast')">
          <span v-if="copied" class="address-copy" role="status">
            <svg width="18" height="18" viewBox="0 0 18 18" fill="none" aria-hidden="true">
              <path d="M3 9.2 7 13 15 5" pathLength="1" stroke="currentColor" stroke-width="2"
                stroke-linecap="round" stroke-linejoin="round" />
            </svg>
            <span>{{ b.t("已复制到剪贴板") }}</span>
          </span>
          <span v-else class="address-value">
            <Icon v-if="b.inPrivate" class="private-indicator" name="shield" :size="16" :title="b.t('无痕浏览')" />
            <Icon v-else-if="!pane && (!tab || tab.url === 'era://newtab')" name="search" :size="17" />
            <span class="address-label" dir="ltr">
              <span class="address-host">{{ address }}</span>
              <span v-if="pageTitle || suffix" class="address-detail">
                <span v-if="pageTitle" class="address-title"> / <bdi>{{ pageTitle }}</bdi></span>
                <bdi v-if="suffix" class="address-path">{{ suffix }}</bdi>
              </span>
            </span>
          </span>
        </Transition>
      </button>
      <div v-if="!pane && web && tab" class="address-tools">
        <button v-if="!b.inPrivate && !b.favoriteById.has(tab.bookmarkId ?? '')" class="icon-button"
          :aria-label="pinLabel" :title="pinLabel" :aria-pressed="tab.pinned" @click="b.send({ type: 'pin', id })">
          <Icon name="toolbarPin" :size="20" />
        </button>
        <button class="icon-button" :aria-label="b.t('复制链接')" :title="b.t('复制链接')" @click="copyLink">
          <Icon name="toolbarLink" :size="20" />
        </button>
        <button class="icon-button" :aria-label="b.t('标签页菜单')" :title="b.t('标签页菜单')" aria-haspopup="menu"
          :aria-expanded="b.contextMenu?.tab?.id === id" @click="showTabMenu">
          <Icon name="toolbarMore" :size="20" />
        </button>
      </div>
    </div>
    <div class="toolbar-actions" data-window-control>
      <button v-if="b.nativePopup && !b.inPrivate && !b.onboardingOpen" ref="extensionTrigger" type="button" class="icon-button extension-menu-trigger"
        :class="{ chosen: extensionsOpen }" :aria-label="b.t('扩展')" :title="b.t('扩展')"
        aria-haspopup="dialog" :aria-expanded="extensionsOpen"
        @click="b.toggleExtensionMenu($event.currentTarget as HTMLElement, id)">
        <Icon name="toolbarExtension" :size="20" />
      </button>
      <slot />
      <button v-if="pane" class="icon-button"
        :aria-label="b.t('关闭分屏')" :title="b.t('关闭分屏')"
        @click="b.send({ type: 'unsplit', keepRight: pane.id === b.active?.id })">
        <Icon name="close" :size="20" />
      </button>
    </div>
  </div>
</template>
