<script setup lang="ts">
import { computed, defineAsyncComponent, nextTick, onMounted, onBeforeUnmount, ref, watch } from "vue";
import { useBrowser } from "./stores/browser";
import LibraryPanel from "./components/browser/LibraryPanel.vue";
import Sidebar from "./components/browser/Sidebar.vue";
import HorizontalTabs from "./components/browser/HorizontalTabs.vue";
import PageToolbar from "./components/browser/PageToolbar.vue";
import PinnedExtensions from "./components/browser/PinnedExtensions.vue";
import SpaceCreatePage from "./components/browser/SpaceCreatePage.vue";
import SpaceEditor from "./components/browser/SpaceEditor.vue";
import SidebarResize from "./components/browser/SidebarResize.vue";
import WindowControls from "./components/browser/WindowControls.vue";
import PageArea from "./components/browser/PageArea.vue";
import CommandBar from "./components/browser/CommandBar.vue";
import Desk from "./components/browser/Desk.vue";
import SettingsPanel from "./components/browser/SettingsPanel.vue";
import TabPreview from "./components/browser/TabPreview.vue";
import TabSwitcher from "./components/browser/TabSwitcher.vue";
import FindBar from "./components/browser/FindBar.vue";
import StatusToast from "./components/browser/StatusToast.vue";
import ActionToast from "./components/browser/ActionToast.vue";
import ErrorToast from "./components/browser/ErrorToast.vue";
import TooltipLayer from "./components/common/TooltipLayer.vue";
import QuitDialog from "./components/browser/QuitDialog.vue";
import PermissionPrompt from "./components/browser/PermissionPrompt.vue";
import Icon from "./components/common/Icon.vue";
import { browserKey, browserKeyUp } from "./lib/browser-key";
import { SPACE_SWIPE } from "./lib/space-swipe";
import { coverage, isSeeThrough } from "./lib/page-frame";
import { frameOf, lookOf } from "./lib/space-look";
import { resizeAppearance } from "./lib/resize-appearance";
import DownloadsPanel from "./components/browser/DownloadsPanel.vue";
import BrowserMenu from "./components/browser/BrowserMenu.vue";
import { shareSnapshot } from "./lib/state-snapshot";
import { useChromeTransition } from "./lib/chrome-transition";
import { useOnboardingExit } from "./lib/onboarding-exit";
const OnboardingPage = defineAsyncComponent(() => import("./components/browser/OnboardingPage.vue"));
const b = useBrowser();
const horizontal = computed(() => !b.onboardingOpen && b.settings.horizontalTabs);
// Keep the mounted sidebar on its current edge until the track has closed.
const sidebarRight = ref(b.settings.sidebarRight);
const switchingSide = computed(() => !horizontal.value && sidebarRight.value !== b.settings.sidebarRight);
function commitSidebarSide() {
  sidebarRight.value = b.settings.sidebarRight;
}
watch([horizontal, () => b.settings.sidebarRight], () => {
  if (horizontal.value || !pageArea.value || b.state.sidebarCollapsed || reduceMotion.value || !b.animationOn("sidebarSlide"))
    commitSidebarSide();
});
const split = computed(() => !b.onboardingOpen && Boolean(b.splitPartner));
const shell = ref<HTMLElement>();
const pageArea = ref<InstanceType<typeof PageArea>>();
const reducedTransparency = matchMedia("(prefers-reduced-transparency: reduce)");
const transparencyReduced = ref(reducedTransparency.matches);
const glassAllowed = computed(() => !b.inPrivate && !b.linux && !transparencyReduced.value);
const shownSpace = computed(() => {
  if (b.spaceCreation) return b.spaceCreation;
  const preview = b.spacePreview;
  return preview && preview.id === b.space?.id ? { ...b.space, ...preview.look } : b.space;
});
const glassActive = computed(() => !b.onboardingOpen && isSeeThrough(shownSpace.value?.translucency) && glassAllowed.value);
const painted = computed<ReturnType<typeof frameOf>>((previous) => shareSnapshot(previous, b.inPrivate ? {
  custom: true, start: "#000000", background: "#000000", cssAngle: 0, grain: 0, hue: 0, neutralGlass: false, theme: "dark",
} : frameOf(shownSpace.value, b.state.theme, glassActive.value)));
watch(() => b.onboardingOpen, (open) => { document.documentElement.dataset.onboarding = String(open); }, { immediate: true, flush: "sync" });
function newGrainTexture() {
  const seed = 1 + Math.floor(Math.random() * 2_147_483_646);
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="128" height="128">
    <filter id="n"><feTurbulence type="fractalNoise" baseFrequency="0.8" numOctaves="2" seed="${seed}" stitchTiles="stitch"/></filter>
    <rect width="128" height="128" filter="url(#n)"/>
  </svg>`;
  return `data:image/svg+xml,${encodeURIComponent(svg)}`;
}
const grainTexture = ref(newGrainTexture());
function refreshGrainTexture() { grainTexture.value = newGrainTexture(); }
// The native window can stay active while focus moves between its WebViews.
watch(() => b.windowDeactivations, refreshGrainTexture);
const gradient = "linear-gradient(var(--frame-gradient-angle), var(--frame-gradient-start), var(--frame-gradient-end))";
const shellStyle = computed<Record<string, string>>((previous) => shareSnapshot(previous, {
  ...(glassActive.value
    ? { "--frame-coverage": String(coverage(shownSpace.value?.translucency)) }
    : {}),
  ...(painted.value.custom
    ? {
        "--frame": painted.value.start,
        "--frame-h": String(painted.value.hue),
        "--shell-bg": painted.value.end ? gradient : painted.value.background,
        "--frame-gradient-start": frameColor(painted.value.start),
        "--frame-gradient-end": frameColor(painted.value.end ?? painted.value.start),
        "--frame-gradient-angle": `${painted.value.cssAngle}deg`,
      }
    : {}),
  "--grain-opacity": String(painted.value.grain * 0.18),
  "--space-columns": String(Math.min(4, b.state.spaces.length)),
  "--grain-image": `url("${grainTexture.value}")`,
}));
function frameColor(color: string) {
  const alpha = glassActive.value ? coverage(shownSpace.value?.translucency) : 1;
  return `color-mix(in srgb, ${color} ${alpha * 100}%, transparent)`;
}
let frameAnimation: Animation | undefined;
let frameGeneration = 0;
let nativeGlass: boolean | undefined;
function syncNativeGlass(enabled: boolean) {
  if (!b.native || nativeGlass === enabled) return;
  nativeGlass = enabled;
  b.send({ type: "glass", enabled });
}
function cancelFrameAnimation() {
  frameGeneration++;
  frameAnimation?.cancel();
  frameAnimation = undefined;
}
function finishFrameAnimation() {
  cancelFrameAnimation();
  syncNativeGlass(glassActive.value);
  shell.value?.dispatchEvent(new Event("frame-background-change"));
}
watch(() => b.settings.reduceMotion, (value) => { document.documentElement.dataset.reduceMotion = String(value); if (value) finishFrameAnimation(); }, { immediate: true });
watch(() => b.animationOn("frame"), enabled => { if (!enabled) finishFrameAnimation(); });
const reducedMotion = matchMedia("(prefers-reduced-motion: reduce)");
const systemMotionReduced = ref(reducedMotion.matches);
const reduceMotion = computed(() => b.settings.reduceMotion || systemMotionReduced.value);
const windowControls = ref<InstanceType<typeof WindowControls>>();
const leavingOnboarding = useOnboardingExit(shell, reduceMotion, () => windowControls.value?.report());
// The shell classes change the button position before the child updates.
watch([split, () => b.state.sidebarCollapsed], ([now], [before]) => {
  if (now || before) windowControls.value?.captureBounds();
});
useChromeTransition(shell, split, computed(() => b.onboardingOpen), reduceMotion, computed(() => b.animationOn("splitToolbar")));
function syncReducedMotion(event: MediaQueryListEvent) { systemMotionReduced.value = event.matches; }
reducedMotion.addEventListener("change", syncReducedMotion);
onBeforeUnmount(() => reducedMotion.removeEventListener("change", syncReducedMotion));
watch(
  () => JSON.stringify(b.inPrivate ? { start: [0, 0, 0], end: [0, 0, 0], angle: 0, dark: true, reduceMotion: true } : resizeAppearance(shownSpace.value, b.state.theme, reduceMotion.value)),
  value => { if (b.native) b.send({ type: "resizeAppearance", ...JSON.parse(value) }); },
  { immediate: true },
);
function frameSnapshot(element: HTMLElement) {
  const style = getComputedStyle(element);
  const hasGradient = style.backgroundImage !== "none";
  return {
    backgroundColor: style.backgroundColor,
    backgroundImage: style.backgroundImage,
    "--frame-gradient-start": hasGradient ? style.getPropertyValue("--frame-gradient-start").trim() : style.backgroundColor,
    "--frame-gradient-end": hasGradient ? style.getPropertyValue("--frame-gradient-end").trim() : style.backgroundColor,
    "--frame-gradient-angle": style.getPropertyValue("--frame-gradient-angle").trim(),
    "--grain-opacity": style.getPropertyValue("--grain-opacity").trim(),
  };
}
// Read the presentation before cancelling, including alpha and gradient stops.
// Only the background changes; chrome and page content remain interactive.
watch(
  // Saving a width or receiving a tab title must not restart the color tween.
  () => JSON.stringify([b.state.theme, lookOf(shownSpace.value), glassActive.value]),
  async () => {
    const theme = painted.value.theme ?? b.state.theme;
    const from = shell.value ? frameSnapshot(shell.value) : undefined;
    cancelFrameAnimation();
    const ticket = frameGeneration;
    document.documentElement.dataset.theme = theme;
    document.documentElement.dataset.color = painted.value.custom ? "custom" : shownSpace.value.color;
    if (painted.value.custom) {
      document.documentElement.style.setProperty("--frame", painted.value.start);
      document.documentElement.style.setProperty("--frame-h", String(painted.value.hue));
    } else {
      document.documentElement.style.removeProperty("--frame");
      document.documentElement.style.removeProperty("--frame-h");
    }
    // Enable the backdrop before alpha begins changing. Keep it behind an
    // outgoing glass space until the frame has become completely opaque.
    if (glassActive.value) syncNativeGlass(true);
    if (!shell.value || !from || !b.animationOn("frame") || reduceMotion.value || transparencyReduced.value) {
      syncNativeGlass(glassActive.value);
      return;
    }
    await nextTick();
    if (ticket !== frameGeneration || !shell.value) return;
    const to = frameSnapshot(shell.value);
    if (JSON.stringify(from) === JSON.stringify(to)) {
      syncNativeGlass(glassActive.value);
      return;
    }
    const frames: Keyframe[] = [from, to];
    if (from.backgroundImage !== "none" || to.backgroundImage !== "none") {
      // A solid is a gradient with identical stops, so transitions to/from a
      // gradient can interpolate without an opaque overlay or an alpha flash.
      for (const frame of frames) {
        frame.backgroundColor = "transparent";
        frame.backgroundImage = gradient;
      }
    }
    const animation = shell.value.animate(frames, {
      duration: SPACE_SWIPE.backgroundDuration, easing: "ease",
    });
    frameAnimation = animation;
    void animation.finished.then(() => {
      if (ticket === frameGeneration) finishFrameAnimation();
    }).catch(() => { /* A newer switch owns the background. */ });
  },
  { immediate: true },
);
watch(
  [() => (b.overlay && !b.sidebarContextMenu) || (b.linux && Boolean(b.downloadsOpen || b.splitControls)),
    () => b.commandOpen, () => b.sidebarContextMenu],
  ([visible, command, sidebarMenu]) => b.send({ type: "overlay", visible, command, ...(sidebarMenu ? { sidebarMenu } : {}) }),
);
function syncTransparency() { transparencyReduced.value = reducedTransparency.matches; }
watch([horizontal, () => b.state.sidebarCollapsed, switchingSide, () => b.overlay, () => b.downloadsOpen, () => b.spaceFormOpen],
  flags => { if (flags.some(Boolean)) b.libraryOpen = false; });
const key = (event: KeyboardEvent) => browserKey(b, event);
const keyUp = (event: KeyboardEvent) => browserKeyUp(b, event);
function previewModifiers(event: KeyboardEvent) {
  b.workspaceHints = b.settings.workspaceNumberHints && !event.isComposing && event.ctrlKey
    && !event.altKey && !event.shiftKey && !event.metaKey;
}
function previewBlur() {
  b.workspaceHints = false;
  refreshGrainTexture();
  if (b.tabSwitcher) b.switchTab({ action: "cancel" });
}
function disableLeavingLayer(layer: Element) {
  (layer as HTMLElement).inert = true;
  if (document.activeElement instanceof HTMLElement && layer.contains(document.activeElement)) {
    document.activeElement.blur();
  }
  layer.setAttribute("aria-hidden", "true");
}
function dismissCommand() { if (b.nativePopup) b.commandOpen = false; }

onMounted(async () => {
  window.addEventListener("keydown", key);
  window.addEventListener("keyup", keyUp);
  if (!b.nativePopup) {
    window.addEventListener("keydown", previewModifiers, true);
    window.addEventListener("keyup", previewModifiers, true);
    window.addEventListener("blur", previewBlur);
  }
  document.addEventListener("pointerdown", dismissCommand, true);
  reducedMotion.addEventListener("change", finishFrameAnimation);
  reducedTransparency.addEventListener("change", syncTransparency);
  if (b.native) document.documentElement.dataset.native = "true";
  if (b.linux) document.documentElement.dataset.platform = "linux";
  if (b.native) {
    // Load the visible texture along with the fonts before revealing the window.
    if (painted.value.grain > 0) {
      const image = new Image();
      image.src = grainTexture.value;
      await Promise.all([document.fonts.ready, image.decode().catch(() => {})]);
    } else {
      await document.fonts.ready;
    }
    requestAnimationFrame(() => {
      requestAnimationFrame(() => b.send({ type: "presented" }));
    });
  }
});
onBeforeUnmount(() => {
  window.removeEventListener("keydown", key);
  window.removeEventListener("keyup", keyUp);
  window.removeEventListener("keydown", previewModifiers, true);
  window.removeEventListener("keyup", previewModifiers, true);
  window.removeEventListener("blur", previewBlur);
  document.removeEventListener("pointerdown", dismissCommand, true);
  reducedMotion.removeEventListener("change", finishFrameAnimation);
  reducedTransparency.removeEventListener("change", syncTransparency);
  finishFrameAnimation();
});
</script>
<template>
  <div
    ref="shell"
    class="browser-shell"
    :class="{
      'horizontal-tabs': horizontal,
      collapsed: !horizontal && b.state.sidebarCollapsed,
      'library-open': b.libraryOpen,
      'sidebar-right': !horizontal && sidebarRight,
      'sidebar-switching': switchingSide,
      'sidebar-hidden': !horizontal && b.state.sidebarCollapsed && b.state.sidebarHidden,
      'sidebar-resizing': b.sidebarResizing,
      glass: glassActive,
      'glass-neutral': glassActive && painted.neutralGlass,
      'custom-frame': painted.custom,
      'space-form-open': Boolean(b.spaceCreation),
      'split-shell': split,
      'split-with-pinned-extensions': split && b.pinnedExtensions.length > 0,
    }"
    :style="shellStyle"
  >
    <WindowControls v-if="b.onboardingOpen" :split="false" reduce-motion />
    <span class="read-aloud-status" aria-live="polite" aria-atomic="true">{{ b.readAloud?.phase === 'loading' ? b.t('正在准备朗读')
      : b.readAloud?.phase === 'speaking' ? b.t('正在朗读') : b.readAloud?.phase === 'paused' ? b.t('朗读已暂停') : '' }}</span>
    <div v-if="b.onboardingOpen || leavingOnboarding" class="onboarding-stage" :inert="leavingOnboarding">
      <OnboardingPage />
    </div>
    <template v-if="!b.onboardingOpen">
    <WindowControls v-if="horizontal" ref="windowControls" :split="false" :reduce-motion="reduceMotion || !b.animationOn('windowControls')">
      <HorizontalTabs />
    </WindowControls>
    <div class="browser-body">
      <aside v-if="horizontal && b.spaceFormOpen" class="sidebar">
        <SpaceCreatePage v-if="b.spaceCreation" />
        <SpaceEditor v-else @dismiss="b.closeSpaceEditor()" />
      </aside>
      <div
        v-if="!horizontal"
        class="sidebar-track"
        :inert="b.state.sidebarCollapsed || switchingSide"
        :aria-hidden="b.state.sidebarCollapsed"
      >
        <Sidebar :inert="b.libraryOpen" />
        <Transition name="library" @before-leave="disableLeavingLayer">
          <LibraryPanel v-if="b.libraryOpen" />
        </Transition>
        <SidebarResize @resize="pageArea?.resizeSidebar($event)" />
      </div>
      <button
        v-if="!horizontal && b.state.sidebarCollapsed && !b.state.sidebarHidden"
        class="reveal-sidebar icon-button"
        :aria-label="b.t('展开侧栏')"
        :data-tooltip="b.t('展开侧栏 (Ctrl+B)')"
        @click="b.send({ type: 'sidebar' })"
      >
        <Icon name="sidebar" /></button
      >
      <PageArea ref="pageArea" :defer-layout="leavingOnboarding" :sidebar-right="sidebarRight" :switching-side="switchingSide" @sidebar-closed="commitSidebarSide">
        <template #titlebar>
          <!-- In split view each pane owns its toolbar. Keep one set of native caption buttons. -->
          <header v-if="horizontal && !split" class="titlebar">
            <PageToolbar data-chrome-motion="titlebar" />
            <div class="titlebar-actions"><PinnedExtensions /></div>
          </header>
          <Teleport v-else-if="!horizontal" to=".browser-shell" defer :disabled="!split">
            <WindowControls ref="windowControls" :split="split" :reduce-motion="reduceMotion || !b.animationOn('windowControls')" />
          </Teleport>
        </template>
        <CommandBar v-if="!b.nativePopup" />
        <FindBar v-if="!b.nativePopup" />
        <StatusToast v-if="!b.nativePopup" />
        <ActionToast v-if="!b.nativePopup" />
      </PageArea>
    </div>
    <Desk v-if="!b.nativePopup" /><SettingsPanel v-if="!b.nativePopup" /><BrowserMenu v-if="!b.nativePopup" /><TabPreview v-if="!b.linux" />
    <TabSwitcher v-if="!b.nativePopup" />
    <ErrorToast v-if="!b.nativePopup" /><DownloadsPanel v-if="!b.nativePopup" />
    </template>
    <Transition name="bubble" :css="b.animationOn('permission')" @before-leave="disableLeavingLayer" appear>
      <PermissionPrompt v-if="!b.nativePopup && b.permissionPrompt && !b.quitOpen"
        :key="b.permissionPrompt.id" :prompt="b.permissionPrompt" auto-focus />
    </Transition>
    <QuitDialog v-if="!b.nativePopup && b.quitOpen" />
    <TooltipLayer />
  </div>
</template>

<style scoped>
.read-aloud-status { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); white-space: nowrap; }
</style>
