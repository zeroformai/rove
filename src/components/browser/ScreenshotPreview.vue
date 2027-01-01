<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from "vue";
import type { ScreenshotPreview } from "../../lib/types";
import { useBrowser } from "../../stores/browser";
import Icon from "../common/Icon.vue";

const props = defineProps<{ preview: ScreenshotPreview }>();
const b = useBrowser();
const card = ref<HTMLElement>();
const image = ref<HTMLImageElement>();
const ready = ref(false);
let timer: ReturnType<typeof setTimeout> | undefined;

function act(action: "shown" | "copy" | "save" | "dismiss") {
  b.send({ type: "screenshotPreviewAction", ticket: props.preview.ticket, action });
}
function pause() { clearTimeout(timer); }
function resume() {
  pause();
  if (card.value && !card.value.matches(":hover, :focus-within")) {
    timer = setTimeout(() => act("dismiss"), 7_000);
  }
}
function leaveFocus() { queueMicrotask(resume); }
const nextFrame = () => new Promise<void>(resolve => requestAnimationFrame(() => resolve()));
onMounted(async () => {
  await image.value?.decode().catch(() => {});
  await nextFrame();
  await nextFrame();
  if (!card.value) return;
  ready.value = true;
  act("shown");
  resume();
});
onBeforeUnmount(pause);
</script>

<template>
  <section
    ref="card" class="screenshot-preview" :aria-label="b.t('截图预览')"
    :style="{ width: `${preview.width}px`, height: `${preview.height}px`, right: `${preview.right}px`, bottom: `${preview.bottom}px` }"
    @pointerenter="pause" @pointerleave="resume" @focusin="pause" @focusout="leaveFocus"
    @keydown.esc.stop.prevent="act('dismiss')"
  >
    <img ref="image" :src="preview.image" :alt="preview.title || b.t('截图预览')" draggable="false" />
    <div class="screenshot-preview-actions" :class="{ 'is-ready': ready }" :inert="!ready">
      <button class="icon-button" type="button" :disabled="!preview.canCopy" :data-tooltip="b.t('复制网页截图')"
        :aria-label="b.t('复制网页截图')" @click="act('copy')"><Icon name="copy" :size="14" /></button>
      <button class="icon-button" type="button" :data-tooltip="b.t('保存网页截图…')"
        :aria-label="b.t('保存网页截图…')" @click="act('save')"><Icon name="savePage" :size="14" /></button>
      <button class="icon-button" type="button" :data-tooltip="b.t('关闭截图预览')"
        :aria-label="b.t('关闭截图预览')" @click="act('dismiss')"><Icon name="close" :size="14" /></button>
    </div>
  </section>
</template>

<style scoped>
.screenshot-preview {
  position: fixed;
  z-index: 84;
  border-radius: 9px;
  background: var(--surface);
  box-shadow: 0 6px 14px rgb(0 0 0 / 27%);
  outline: 1px solid color-mix(in srgb, var(--ink) 16%, transparent);
  outline-offset: -1px;
}
.screenshot-preview img {
  display: block;
  width: 100%;
  height: 100%;
  border-radius: inherit;
}
.screenshot-preview-actions {
  position: absolute;
  right: 0;
  top: calc(100% + 6px);
  visibility: hidden;
  display: flex;
  gap: 2px;
  padding: 2px;
  border: 1px solid color-mix(in srgb, var(--ink) 13%, transparent);
  border-radius: 9px;
  background: var(--surface);
  box-shadow: 0 3px 10px #0003;
}
.screenshot-preview-actions.is-ready { visibility: visible; }
.screenshot-preview-actions .icon-button { width: 24px; height: 24px; }
</style>
