<script setup lang="ts">
import { computed } from "vue";
import roveIcon from "../../../native/assets/icon.png";
import { UPDATE_CHANNELS, isUpdateSource, isUpdateSourceFor, updateChannelDetail, updateSourcesFor } from "../../lib/settings";
import { useBrowser } from "../../stores/browser";
import Icon from "../common/Icon.vue";

const props = defineProps<{ tabId: string }>();
const emit = defineEmits<{ confirmUpdate: [offerId: string] }>();
const b = useBrowser();
const version = __APP_VERSION__;
const statusIcon = computed(() => {
  if (b.updating) return "spinner";
  switch (b.updateStatus.phase) {
    case "ready": return "check";
    case "current": return "check";
    case "error": return "warning";
    default: return "reload";
  }
});
const channelId = computed(() => `update-channel-${props.tabId}`);
const sourceId = computed(() => `update-source-${props.tabId}`);
const updateSources = computed(() => updateSourcesFor(b.settings.updateChannel));

function changeChannel(event: Event) {
  const channel = (event.target as HTMLSelectElement).value;
  b.send({ type: "settingsUpdate", settings: { ...b.settings, updateChannel: channel } });
}
function changeSource(event: Event) {
  const source = (event.target as HTMLSelectElement).value;
  if (!isUpdateSource(source) || !isUpdateSourceFor(b.settings.updateChannel, source)) return;
  const key = b.settings.updateChannel === "canary" ? "canaryUpdateSource" : "previewUpdateSource";
  b.send({ type: "settingsUpdate", settings: { ...b.settings, [key]: source } });
}
</script>

<template>
  <div class="settings-about">
    <section class="about-card" :aria-label="b.t('版本与软件更新')">
      <div class="about-brand">
        <img :src="roveIcon" alt="" width="52" height="52" draggable="false" />
        <div>
          <h3>Rove</h3>
          <p>{{ b.t('版本 {version}', { version }) }} <span aria-hidden="true">·</span> {{ b.linux ? 'Linux / WebKitGTK' : 'Windows / WebView2' }}</p>
        </div>
      </div>

      <div class="about-update" :data-phase="b.updateStatus.phase">
        <span class="about-update-icon">
          <Icon :name="statusIcon" :size="19" :class="{ 'reload-spinner': b.updating }" />
        </span>
        <div class="setting-description">
          <strong>{{ b.t('软件更新') }}</strong>
          <p role="status">{{ b.message(b.updateStatus.message || (b.linux ? '检查 GitLab 上的 Linux Canary 更新。' : '检查所选通道是否有新版本。')) }}</p>
        </div>
        <div class="about-update-actions">
          <button v-if="b.updateStatus.phase === 'ready' && b.updateStatus.offerId" class="primary-button" @click="emit('confirmUpdate', b.updateStatus.offerId)">
            {{ b.t('更新并重启…') }}
          </button>
          <button v-else class="setting-button" :disabled="b.updating" @click="b.checkUpdates()">
            {{ b.t('检查更新') }}
          </button>
          <button v-if="b.updateStatus.hasDriveDownload && b.updateStatus.offerId" class="setting-button" @click="b.openUpdateDrive(b.updateStatus.offerId)">
            {{ b.t('从 Google Drive 下载 ↗') }}
          </button>
        </div>
      </div>

      <div class="setting-row about-channel">
        <div class="setting-description">
          <label :for="'auto-check-updates-' + tabId">{{ b.t('自动检查更新') }}</label>
          <p>{{ b.t('启动 Rove 时检查并下载可用更新，重启前会征求你的确认。') }}</p>
        </div>
        <button
          :id="'auto-check-updates-' + tabId"
          class="setting-toggle"
          role="switch"
          :aria-checked="b.settings.autoCheckUpdates"
          @click="b.send({ type: 'settingsUpdate', settings: { ...b.settings, autoCheckUpdates: !b.settings.autoCheckUpdates } })"
        ><span /></button>
      </div>

      <div v-if="!b.linux" class="setting-row about-channel">
        <div class="setting-description">
          <label :for="channelId">{{ b.t('更新通道') }}</label>
          <p :id="`${channelId}-detail`">{{ b.t(updateChannelDetail(b.settings.updateChannel)) }}</p>
        </div>
        <select
          :id="channelId"
          class="setting-select"
          :aria-describedby="`${channelId}-detail`"
          :disabled="b.updating"
          :value="b.settings.updateChannel"
          @change="changeChannel"
        >
          <option v-for="[id, title] in UPDATE_CHANNELS" :key="id" :value="id">{{ title }}</option>
        </select>
      </div>
      <div v-if="!b.linux" class="setting-row about-channel">
        <div class="setting-description">
          <label :for="sourceId">{{ b.t('更新来源') }}</label>
          <p :id="`${sourceId}-detail`">{{ b.t('选择当前通道下载更新包的位置。下载后仍需确认才会重启。') }}</p>
        </div>
        <select
          :id="sourceId"
          class="setting-select"
          :aria-describedby="`${sourceId}-detail`"
          :disabled="b.updating"
          :value="b.updateSource"
          @change="changeSource"
        >
          <option v-for="[id, title] in updateSources" :key="id" :value="id">{{ title }}</option>
        </select>
      </div>
    </section>
  </div>
</template>
