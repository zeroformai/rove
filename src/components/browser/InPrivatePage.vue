<script setup lang="ts">
import { useBrowser } from "../../stores/browser";
import Icon from "../common/Icon.vue";

const b = useBrowser();
const props = defineProps<{ tabId?: string }>();
</script>

<template>
  <section class="private-page" :aria-label="b.t('无痕浏览')">
    <div class="private-content">
      <Icon class="emblem" name="shield" :size="38" />
      <h1>InPrivate</h1>
      <p>{{ b.t("每个无痕窗口都有独立的 Cookie 和网站数据。") }}</p>
      <button type="button" @click="b.openCommand('edit', props.tabId)">
        <Icon name="search" :size="17" />
        <span>{{ b.t('搜索或输入地址') }}</span>
        <kbd v-if="b.shortcutLabel('address')">{{ b.shortcutLabel('address') }}</kbd>
      </button>
      <ul>
        <li><Icon name="history" :size="16" />{{ b.t("关闭此窗口后，Rove 会清除本次浏览记录、Cookie 和网站数据。") }}</li>
        <li><Icon name="download" :size="16" />{{ b.t("下载的文件会保留在设备上。") }}</li>
        <li><Icon name="globe" :size="16" />{{ b.t("你访问的网站和网络管理员仍可能看到你的活动。") }}</li>
      </ul>
    </div>
  </section>
</template>

<style scoped>
.private-page {
  --kbd-bg: oklch(27.4% 0.006 286.033);
  --kbd-fg: oklch(70.5% 0.015 286.067);
  container-type: inline-size;
  display: grid;
  height: 100%;
  overflow: auto;
  padding: clamp(16px, 4%, 36px);
  background: radial-gradient(ellipse at 50% 35%, #15151c, #000 70%);
  color: #f5f5f7;
  text-align: center;
}
.private-content { margin: auto; width: min(100%, 480px); min-width: 0; }
.emblem { color: #c5c5ff; }
h1 { margin: 12px 0 8px; font-size: 32px; font-weight: 600; letter-spacing: -1px; }
p, ul { margin: 0; font-size: 13px; line-height: 1.65; color: #b9b9c4; }
button {
  display: flex;
  align-items: center;
  width: 100%;
  gap: 12px;
  margin: 28px 0;
  padding: 14px 16px;
  background: #202026;
  border: 1px solid #42424c;
  border-radius: 14px;
  color: #e2e2e8;
  cursor: text;
}
button:hover { border-color: #888896; }
button:focus-visible { outline: 2px solid #c5c5ff; outline-offset: 3px; }
kbd { margin-left: auto; }
ul { display: grid; gap: 14px; padding: 0 8px; text-align: left; }
li { display: grid; grid-template-columns: 16px 1fr; gap: 12px; }
li svg { margin-top: 3px; color: #c5c5ff; }
@container (max-width: 300px) {
  kbd { display: none; }
  ul { padding: 0; }
}
</style>
