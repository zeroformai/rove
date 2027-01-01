<script setup lang="ts">
// Welcome flow adapted from Zigzag, Copyright 2026 Zigao Wang, Apache-2.0.
// Rove's split-panel onboarding reuses the live space editor and native settings.
import { computed, nextTick, onMounted, onScopeDispose, ref, watch } from "vue";
import ImportIcon from "kubai-icons-vue/icons/import";
import Palette from "kubai-icons-vue/icons/palette";
import AppWindow from "kubai-icons-vue/icons/app-window";
import Search from "kubai-icons-vue/icons/search";
import Pin from "kubai-icons-vue/icons/pin";
import GlobeCheck from "kubai-icons-vue/icons/globe-check";
import Gauge from "kubai-icons-vue/line/icons/gauge";
import MemoryStick from "kubai-icons-vue/line/icons/memory-stick";
import TabGroup from "kubai-icons-vue/line/icons/app-windows";
import Sliders from "kubai-icons-vue/line/icons/sliders";
import Focus from "kubai-icons-vue/line/icons/focus";
import Layers from "kubai-icons-vue/line/icons/layers";
import Compass from "kubai-icons-vue/line/icons/compass";
import { useBrowser } from "../../stores/browser";
import { ONBOARDING_SITES, ONBOARDING_STEPS, otherFavorites, selectedSiteIds } from "../../lib/onboarding";
import { MAX_FAVORITES } from "../../lib/favorites";
import "../../styles/onboarding.css";
import Icon from "../common/Icon.vue";
import OnboardingLogo from "./OnboardingLogo.vue";
import OnboardingGreeting from "./OnboardingGreeting.vue";
import DataImportPicker from "./DataImportPicker.vue";
import SpaceEditor from "./SpaceEditor.vue";

const b = useBrowser();
// Keep the native flow on its last choice until the user starts browsing.
const showCompletion = ref(false);
const step = computed(() => showCompletion.value ? "complete" : b.state.onboarding?.step || "hello");
const index = computed(() => step.value === "complete" ? ONBOARDING_STEPS.length : ONBOARDING_STEPS.indexOf(step.value));
const backward = ref(false);
const reducedMotion = matchMedia("(prefers-reduced-motion: reduce)");
const systemReduced = ref(reducedMotion.matches);
function syncMotion() { systemReduced.value = reducedMotion.matches; }
reducedMotion.addEventListener("change", syncMotion);
onScopeDispose(() => reducedMotion.removeEventListener("change", syncMotion));
const motion = computed(() => !systemReduced.value && !b.settings.reduceMotion && b.animationOn("onboarding"));
const playingIcon = ref(false);
watch([step, motion], ([page, enabled], _, cleanup) => {
  playingIcon.value = false;
  if (!enabled || page === "hello" || page === "complete") return;
  // Start once the title is visible, then return Kubai to its resting pose.
  const start = window.setTimeout(() => { playingIcon.value = true; }, 180);
  const end = window.setTimeout(() => { playingIcon.value = false; }, 640);
  cleanup(() => { clearTimeout(start); clearTimeout(end); });
}, { immediate: true });
const heading = ref<HTMLElement>();
const picked = ref<string[]>(selectedSiteIds(b.state));
const makeDefault = ref(false);
const limitNotice = ref("");
const busy = ref(false);
const importer = ref<InstanceType<typeof DataImportPicker>>();
const remaining = computed(() => Math.max(0, MAX_FAVORITES - otherFavorites(b.state).length));
const progressSteps = ONBOARDING_STEPS.slice(1);
const titleIcons = { bring: ImportIcon, spaces: Palette, tabs: AppWindow, search: Search, sites: Pin, ready: GlobeCheck };
const titles = computed(() => ({
  hello: b.t("欢迎使用 Rove"), bring: b.t("把熟悉的内容\n带过来。"), spaces: b.t("你的空间，\n你的色彩。"),
  tabs: b.t("选择你的\n标签页布局。"), search: b.t("选择你的\n搜索引擎。"),
  sites: b.t("把常用的网站，\n放在手边。"), ready: b.t("将 Rove 设为\n默认浏览器？"),
}));
const subtitles = computed(() => ({
  hello: "", bring: b.t("选择一个浏览器，导入书签、历史记录和密码，从熟悉的地方继续。"),
  spaces: b.t("为你的空间挑选专属色彩，让每一次打开浏览器，都更像你。"),
  tabs: b.t("水平布局会隐藏侧栏和资料库。你可以随时在「设置 → 外观」中切换布局。"),
  search: b.t("选择你喜欢的默认搜索引擎。之后也可以随时在设置中更改。"),
  sites: b.settings.horizontalTabs ? b.t("把常用网站固定在顶部标签栏，随时打开。") : b.t("选择你最常用的网站，把它们留在侧栏顶部，随时打开。"),
  ready: b.t("让来自其他应用的链接在 Rove 中打开。你可以随时更改这个选择。"),
}));
const tabLayouts = [
  { horizontal: true, label: "水平标签页" }, { horizontal: false, label: "垂直标签页" },
] as const;
const engines = [
  { id: "google", title: "Google" }, { id: "bing", title: "Bing" }, { id: "duckDuckGo", title: "DuckDuckGo" },
];
const benefits = [
  { icon: Gauge, label: "更好的性能" },
  { icon: MemoryStick, label: "更低的内存占用" },
  { icon: TabGroup, label: "流畅的多标签管理" },
  { icon: Sliders, label: "更高的自由度" },
  { icon: Focus, label: "无干扰界面" },
  { icon: Layers, label: "独立的工作空间" },
  { icon: Compass, label: "回归浏览本身" },
] as const;
const primaryTitle = computed(() => step.value === "bring" && importer.value?.canImport ? b.t("导入所选数据") : b.t("继续"));
const importing = computed(() => step.value === "bring" && b.importBusy && b.importPhase === "importing");
watch(index, async (current, previous) => {
  backward.value = current < previous;
  busy.value = false; limitNotice.value = "";
  if (step.value === "sites") picked.value = selectedSiteIds(b.state);
  await nextTick(); heading.value?.focus({ preventScroll: true });
});
watch(() => b.error, (value) => { if (value) busy.value = false; });
function select(id: string) {
  limitNotice.value = "";
  if (picked.value.includes(id)) picked.value = picked.value.filter((item) => item !== id);
  else if (picked.value.length < remaining.value) picked.value.push(id);
  else limitNotice.value = b.t("最多置顶 {count} 个网站，请先取消一个已选网站。", { count: MAX_FAVORITES });
}
function selectEngine(id: string) {
  b.send({ type: "settingsUpdate", settings: { ...b.settings, searchEngine: id } });
}
function selectLayout(horizontalTabs: boolean) {
  b.send({ type: "settingsUpdate", settings: { ...b.settings, horizontalTabs } });
}
function advance(skip = false) {
  if (busy.value || b.importBusy) return;
  if (step.value === "bring" && !skip && importer.value?.canImport) { importer.value.run(); return; }
  busy.value = true;
  if (step.value === "ready") showCompletion.value = true;
  else if (step.value === "complete") b.finishOnboarding(!b.linux && makeDefault.value);
  else b.send({ type: "onboardingAdvance", step: step.value, skip, sites: [...picked.value] });
  if (!b.native) busy.value = false;
}
function back() {
  if (busy.value || b.importBusy || index.value === 0) return;
  if (step.value === "complete") showCompletion.value = false;
  else b.send({ type: "onboardingBack", step: step.value });
}
function key(event: KeyboardEvent) {
  if (event.defaultPrevented || event.isComposing || event.ctrlKey || event.altKey || event.metaKey) return;
  const target = event.target as HTMLElement;
  if (target.closest('input, textarea, select, [contenteditable="true"], [role="slider"]')) return;
  if (event.key === "Escape" && index.value > 0) { event.preventDefault(); back(); }
  else if (event.key === "Enter" && !target.closest("button, a")) { event.preventDefault(); advance(); }
}
function focusHeading() { heading.value?.focus({ preventScroll: true }); }
function retirePage(page: Element) {
  // The outgoing page stays painted while the incoming one takes focus.
  (page as HTMLElement).inert = true;
  page.setAttribute("aria-hidden", "true");
  page.querySelectorAll("#onboarding-title, #onboarding-subtitle").forEach(el => el.removeAttribute("id"));
}
onMounted(focusHeading);
</script>

<template>
  <div class="onboarding-flow" :class="{ moving: motion, finished: showCompletion }" aria-hidden="true">
    <div class="onboarding-finish-background"></div>
  </div>
  <main class="onboarding" :class="{ backward }" :data-step="step" :aria-label="b.t('Rove 欢迎引导')" @keydown="key">
    <Transition name="onboarding-page" :css="motion" :duration="{ enter: 340, leave: 160 }" @before-leave="retirePage">
      <section v-if="step === 'hello'" key="hello" class="onboarding-hello" aria-labelledby="onboarding-title">
        <h1 id="onboarding-title" ref="heading" class="sr-only" tabindex="-1">{{ titles.hello }}</h1>
        <OnboardingGreeting />
        <button class="onboarding-primary onboarding-start" :disabled="busy" @click="advance()">{{ b.t('开始设置') }} <Icon name="arrow" :size="18" /></button>
        <p v-if="b.error" class="onboarding-error" role="alert">{{ b.message(b.error) }}</p>
      </section>
      <section v-else-if="step === 'complete'" key="complete" class="onboarding-complete" :class="{ reveal: motion }" aria-labelledby="onboarding-title">
        <h1 id="onboarding-title" ref="heading" tabindex="-1" lang="en">
          <svg viewBox="0 0 36 28" fill="none" aria-hidden="true">
            <path d="M3 14 12.5 23.5 33 3" stroke="currentColor" stroke-width="4" stroke-linecap="round" pathLength="1" />
          </svg>
          You're all set!
        </h1>
        <h2>{{ b.t('现在您有了：') }}</h2>
        <ul>
          <li v-for="(benefit, i) in benefits" :key="benefit.label" :style="{ '--order': i }">
            <component :is="benefit.icon" size="1.4em" trigger="none" aria-hidden="true" />
            {{ b.t(benefit.label) }}
          </li>
        </ul>
        <button class="onboarding-finish" :style="{ '--order': benefits.length }" :disabled="busy" @click="advance()">
          {{ b.t('开始使用') }}
          <svg viewBox="0 0 32 24" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <path d="M2 10.5Q8 13 19 12" opacity=".5" />
            <path d="M19 12h11M19 3q5 5 11 9-6 4-11 9" />
          </svg>
        </button>
        <p v-if="b.error" class="onboarding-error" role="alert">{{ b.message(b.error) }}</p>
      </section>
      <section v-else :key="step" class="onboarding-step" aria-labelledby="onboarding-title" aria-describedby="onboarding-subtitle">
        <div class="onboarding-copy">
          <button class="onboarding-back" :disabled="busy || b.importBusy" @click="back"><Icon name="back" :size="18" />{{ b.t('返回') }}</button>
          <div class="onboarding-introduction">
            <h1 id="onboarding-title" ref="heading" tabindex="-1">
              <component :is="titleIcons[step]" size="1.4em" color="var(--onboard-accent)" trigger="none" :hover="playingIcon" aria-hidden="true" />
              <span>{{ titles[step] }}</span>
            </h1>
            <p id="onboarding-subtitle" class="onboarding-subtitle">{{ subtitles[step] }}</p>
          </div>
          <footer class="onboarding-footer">
            <p v-if="b.error" class="onboarding-error" role="alert">{{ b.message(b.error) }}</p>
            <button class="onboarding-primary" :disabled="busy || b.importBusy" @click="advance()">
              <Icon v-if="importing" name="spinner" class="reload-spinner" :size="18" />
              {{ importing ? b.t('正在导入，请稍候…') : b.importBusy ? b.t('请稍候…') : primaryTitle }}
            </button>
            <span v-if="step === 'bring'" class="sr-only" role="status">{{ importing ? b.t('正在导入，请稍候…') : '' }}</span>
            <button v-if="step === 'sites' || step === 'bring'" class="onboarding-skip" :disabled="busy || b.importBusy" @click="advance(true)">{{ step === 'sites' ? b.t('暂时跳过') : b.t('跳过') }}</button>
            <ol class="onboarding-progress" :aria-label="b.t('引导进度')">
              <li v-for="(name, i) in progressSteps" :key="name" :class="{ current: index === i + 1, done: index > i + 1 }" :aria-current="index === i + 1 ? 'step' : undefined">
                <span class="sr-only">{{ b.t('第 {step} 步，共 {total} 步', { step: i + 1, total: progressSteps.length }) }}</span>
              </li>
            </ol>
          </footer>
        </div>
        <div class="onboarding-visual" :class="`onboarding-visual-${step}`">
            <p v-if="step === 'bring' && b.linux">{{ b.t('Linux 版暂未支持导入浏览器数据。') }}</p>
            <DataImportPicker v-else-if="step === 'bring'" ref="importer" />
          <div v-else-if="step === 'spaces'" class="onboarding-space-preview">
            <div class="onboarding-theme" role="group" :aria-label="b.t('外观模式')">
              <button :aria-pressed="b.state.theme === 'light'" :aria-label="b.t('浅色模式')" @click="b.state.theme !== 'light' && b.send({ type: 'theme' })"><Icon name="sun" :size="19" /></button>
              <button :aria-pressed="b.state.theme === 'dark'" :aria-label="b.t('深色模式')" @click="b.state.theme !== 'dark' && b.send({ type: 'theme' })"><Icon name="moon" :size="19" /></button>
            </div>
            <SpaceEditor embedded />
          </div>
          <div v-else-if="step === 'tabs'" class="onboarding-layouts" role="radiogroup" :aria-label="b.t('标签页布局')">
            <label v-for="layout in tabLayouts" :key="layout.label" class="onboarding-layout">
              <span>{{ b.t(layout.label) }}<span v-if="layout.horizontal" class="horizontal-tabs-beta" aria-hidden="true">BETA</span></span>
              <span class="onboarding-layout-preview" :class="{ top: layout.horizontal, right: !layout.horizontal && b.settings.sidebarRight }" aria-hidden="true" />
              <input class="onboarding-radio" type="radio" name="tab-layout" :value="layout.horizontal"
                :aria-description="layout.horizontal ? 'BETA' : undefined" :checked="b.settings.horizontalTabs === layout.horizontal" @change="selectLayout(layout.horizontal)" />
            </label>
          </div>
          <div v-else-if="step === 'search'" class="onboarding-choices" role="radiogroup" :aria-label="b.t('默认搜索引擎')">
            <label v-for="engine in engines" :key="engine.id" class="onboarding-choice" :class="{ selected: b.settings.searchEngine === engine.id }">
              <input type="radio" name="search-engine" :value="engine.id" :checked="b.settings.searchEngine === engine.id" @change="selectEngine(engine.id)" />
              <strong>{{ engine.title }}</strong><span class="onboarding-choice-art" :class="`brand-${engine.id}`"><OnboardingLogo :name="engine.id" /></span>
            </label>
            <p v-if="!engines.some(engine => engine.id === b.settings.searchEngine)" class="onboarding-existing-engine">{{ b.t('已保留你在设置中选择的搜索引擎。') }}</p>
          </div>
          <div v-else-if="step === 'sites'" class="onboarding-sites-window">
            <div class="onboarding-window-dots" aria-hidden="true"><i /><i /><i /></div>
            <div class="onboarding-site-grid" role="group" :aria-label="b.t('选择常用网站')">
              <button v-for="site in ONBOARDING_SITES" :key="site.id" class="onboarding-site" :class="{ selected: picked.includes(site.id) }" :aria-pressed="picked.includes(site.id)" :aria-label="site.title" @click="select(site.id)">
                <OnboardingLogo :name="site.id" :glyph="site.glyph" :color="site.color" />
                <span class="onboarding-site-title">{{ site.title }}</span><span class="onboarding-site-check" aria-hidden="true"><Icon v-if="picked.includes(site.id)" name="check" :size="12" /></span>
              </button>
            </div>
            <div class="onboarding-sites-status" aria-live="polite">
              <span>{{ b.t('已选 {count} / {max}', { count: picked.length, max: remaining }) }}</span>
              <p :class="{ 'onboarding-limit': limitNotice }">{{ limitNotice || (b.settings.horizontalTabs ? b.t('之后也可以随时在标签栏中调整。') : b.t('之后也可以随时在侧栏中调整。')) }}</p>
            </div>
          </div>
          <div v-else class="onboarding-ready">
            <div v-if="!b.linux" class="onboarding-choices" role="radiogroup" :aria-label="b.t('默认浏览器偏好')">
              <label class="onboarding-choice" :class="{ selected: makeDefault }"><input v-model="makeDefault" type="radio" name="make-default" :value="true" :aria-label="b.t('设为默认')" /><span><strong>{{ b.t('是的，') }}</strong>{{ b.t('将 Rove 设为默认。') }}</span></label>
              <label class="onboarding-choice" :class="{ selected: !makeDefault }"><input v-model="makeDefault" type="radio" name="make-default" :value="false" :aria-label="b.t('暂时不用')" /><span><strong>{{ b.t('暂时不用，') }}</strong>{{ b.t('我想先探索一下。') }}</span></label>
            </div>
            <p v-if="!b.linux" class="onboarding-ready-note">{{ !b.native ? b.t('当前为界面预览，不会更改系统默认浏览器。') : b.defaultBrowser?.http && b.defaultBrowser?.https ? b.t('Rove 已是默认浏览器。') : makeDefault ? b.t('点击“开始使用”后，在 Windows 设置中选择 Rove。') : b.t('你可以稍后在设置中更改默认浏览器。') }}</p>
          </div>
        </div>
      </section>
    </Transition>
  </main>
</template>
