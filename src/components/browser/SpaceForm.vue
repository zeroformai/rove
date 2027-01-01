<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref, useId, watch } from "vue";
import { useBrowser } from "../../stores/browser";
import type { LookFields } from "../../lib/space-look";
import Icon from "../common/Icon.vue";
import SpaceIdentityEditor from "./SpaceIdentityEditor.vue";
import SpaceLookEditor from "./SpaceLookEditor.vue";

const props = defineProps<{ look: LookFields; editing?: boolean; saving?: boolean; inactive?: boolean }>();
const emit = defineEmits<{
  submit: [];
  dismiss: [restoreFocus: boolean];
  preview: [look: LookFields];
  commit: [look: LookFields];
  closeTheme: [];
}>();
const name = defineModel<string>("name", { required: true });
const icon = defineModel<string>("icon");
const b = useBrowser();
const id = useId();
const form = ref<HTMLFormElement>();
const themePanel = ref<HTMLElement>();
const themeButton = ref<HTMLButtonElement>();
const picking = ref(false);
const themeOpen = ref(false);
// Start each opening with a fresh draft and keep it mounted through the exit.
const themeSession = ref(0);

// Keep the native cutout until the theme panel finishes its exit animation.
watch(themeSession, (session, _, cleanup) => {
  const panel = themePanel.value;
  const layer = panel?.parentElement;
  if (!props.editing || !session || !layer || !b.native) return;
  const update = () => {
    const { x, y, width, height } = layer.getBoundingClientRect();
    const radius = parseFloat(getComputedStyle(panel).borderTopLeftRadius);
    b.spaceThemeRect = { x, y, width, height, corners: [radius, radius, radius, radius] };
  };
  const observer = new ResizeObserver(update);
  observer.observe(layer);
  window.addEventListener("resize", update);
  update();
  cleanup(() => {
    observer.disconnect();
    window.removeEventListener("resize", update);
    b.spaceThemeRect = undefined;
  });
}, { flush: "post" });

function closeTheme(restoreFocus = false) {
  if (!themeOpen.value) return;
  themeOpen.value = false;
  emit("closeTheme");
  if (restoreFocus) themeButton.value?.focus();
}
watch(picking, (open) => { if (open) closeTheme(); });
watch(() => props.inactive, (inactive) => { if (inactive) { themeOpen.value = false; picking.value = false; } });
function toggleTheme() {
  if (themeOpen.value) closeTheme();
  else {
    picking.value = false;
    themeSession.value++;
    themeOpen.value = true;
  }
}
function key(event: KeyboardEvent) {
  if (props.inactive || event.defaultPrevented || event.key !== "Escape" || event.isComposing || b.browserMenuOpen) return;
  event.preventDefault();
  event.stopPropagation();
  if (themeOpen.value) closeTheme(true);
  else if (picking.value) {
    picking.value = false;
    form.value?.querySelector<HTMLButtonElement>(".space-icon-trigger")?.focus();
  } else if (!props.saving) emit("dismiss", true);
}
function outside(event: PointerEvent) {
  const target = event.target;
  if (props.inactive || !(target instanceof Element) || themePanel.value?.contains(target) || target.closest(".space-icon-layer")) return;
  if (!themeButton.value?.contains(target)) closeTheme();
  if (props.editing && !form.value?.closest(".sidebar")?.contains(target)) emit("dismiss", false);
}
onMounted(() => {
  form.value?.querySelector<HTMLInputElement>(".space-name-input input")?.focus({ preventScroll: true });
  window.addEventListener("keydown", key);
  window.addEventListener("pointerdown", outside, true);
});
onBeforeUnmount(() => {
  window.removeEventListener("keydown", key);
  window.removeEventListener("pointerdown", outside, true);
});
</script>

<template>
  <form
    ref="form"
    class="space-form"
    :role="editing ? 'dialog' : undefined"
    :aria-label="editing ? b.t('编辑空间') : undefined"
    :aria-labelledby="editing ? undefined : `${id}-title`"
    :aria-busy="saving"
    @submit.prevent="emit('submit')"
  >
    <div class="space-form-scroll">
      <header class="space-form-heading">
        <h1 :id="`${id}-title`">{{ editing ? b.t('编辑 Space') : b.t('创建 Space') }}</h1>
        <p>{{ editing ? b.t('更改当前 Space 的名称、图标与主题。') : b.t('用 Space 整理你的标签页与浏览会话。') }}</p>
      </header>
      <div class="space-form-fields">
        <SpaceIdentityEditor v-model:name="name" v-model:icon="icon" v-model:picking="picking" :sidebar-editor="editing" :placeholder="b.t('Space 名称')" />
        <div class="space-form-profile"><span>{{ b.t('配置') }}</span><span>{{ b.t('默认') }}</span></div>
        <button ref="themeButton" type="button" class="space-theme-button" :aria-expanded="themeOpen" :aria-controls="`${id}-theme`" @click="toggleTheme">{{ b.t('主题…') }}</button>
      </div>
    </div>
    <div class="space-form-actions">
      <p v-if="b.error" role="alert">{{ b.message(b.error) }}</p>
      <slot />
    </div>
    <Teleport to="body">
      <Transition name="bubble" :css="b.animationOn('spaceTheme')" @after-leave="themeSession = 0">
        <div v-show="themeOpen" class="space-form-theme-layer" :class="{ 'is-reopening': themeSession > 1, 'sidebar-right': !b.settings.horizontalTabs && b.settings.sidebarRight }" :inert="!themeOpen">
          <section :id="`${id}-theme`" ref="themePanel" class="space-editor-panel space-form-theme bubble-surface" role="region" :aria-label="b.t('Space 主题')">
            <header><h2>{{ b.t('主题') }}</h2><button type="button" class="icon-button" :aria-label="b.t('关闭主题')" @click="closeTheme(true)"><Icon name="close" :size="14" /></button></header>
            <SpaceLookEditor v-if="themeSession" :key="themeSession" :space="look" :dark="b.state.theme === 'dark'" @preview="emit('preview', $event)" @commit="emit('commit', $event)" />
          </section>
        </div>
      </Transition>
    </Teleport>
  </form>
</template>

<style src="../../styles/space-form.css"></style>
