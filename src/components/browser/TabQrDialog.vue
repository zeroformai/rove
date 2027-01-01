<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { useBrowser } from "../../stores/browser";
import { pageQr } from "../../lib/page-qr";

const props = defineProps<{ url: string }>();
const emit = defineEmits<{ close: [] }>();
const b = useBrowser();
const dialog = ref<HTMLDialogElement>();
const qr = computed(() => {
  try { return pageQr(props.url); } catch { return undefined; }
});
onMounted(() => dialog.value?.showModal());
</script>

<template>
  <dialog ref="dialog" class="tab-qr-dialog" aria-labelledby="tab-qr-title"
    @keydown.stop @cancel.prevent="emit('close')">
    <h2 id="tab-qr-title">{{ b.t('网页二维码') }}</h2>
    <template v-if="qr">
      <p>{{ b.t('用手机相机扫码，继续浏览这个网页。') }}</p>
      <svg :viewBox="`0 0 ${qr.size} ${qr.size}`" shape-rendering="crispEdges" aria-hidden="true">
        <rect :width="qr.size" :height="qr.size" fill="#fff" />
        <path :d="qr.path" fill="#000" />
      </svg>
      <p class="tab-qr-url" :data-tooltip="qr.url" data-tooltip-overflow>{{ qr.url }}</p>
    </template>
    <p v-else role="alert">{{ b.t('无法生成二维码。网址可能太长，或包含登录凭据。') }}</p>
    <button type="button" class="primary-button" autofocus @click="emit('close')">{{ b.t('关闭') }}</button>
  </dialog>
</template>

<style scoped>
.tab-qr-dialog {
  width: min(360px, calc(100vw - 32px));
  max-height: calc(100dvh - 32px);
  margin: auto;
  padding: 18px;
  border: 1px solid color-mix(in srgb, var(--ink) 12%, transparent);
  border-radius: 14px;
  box-sizing: border-box;
  background: var(--panel);
  color: var(--ink);
  text-align: center;
}
.tab-qr-dialog::backdrop { background: rgb(0 0 0 / 0.28); }
.tab-qr-dialog h2 { margin: 0; font-size: 18px; }
.tab-qr-dialog p { margin: 8px 0 12px; color: var(--quiet); font-size: 13px; }
.tab-qr-dialog svg { display: block; width: min(100%, 292px); margin: 0 auto; }
.tab-qr-dialog .tab-qr-url { overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
</style>
