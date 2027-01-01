<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, useId } from "vue";
import { permissions, type PermissionPrompt } from "../../lib/permissions";
import { useBrowser } from "../../stores/browser";
import Icon from "../common/Icon.vue";

const props = defineProps<{ prompt: PermissionPrompt; autoFocus?: boolean }>();
const b = useBrowser();
const remember = ref('scope' in props.prompt && props.prompt.canRemember && props.prompt.remember);
const panel = ref<HTMLElement>();
const canAllow = ref(false);
const questionId = useId();
const requesterId = useId();
const permission = computed(() => 'scope' in props.prompt ? permissions[props.prompt.scope.kind] : undefined);
const external = computed(() => 'external' in props.prompt ? props.prompt.external : undefined);
const paneStyle = computed(() => {
  const { x, y, width, height } = props.prompt.pane;
  return { left: `${x}px`, top: `${y}px`, width: `${width}px`, height: `${height}px` };
});
let timer: ReturnType<typeof setTimeout>;
onMounted(() => {
  if (props.autoFocus) panel.value?.focus({ preventScroll: true });
  timer = setTimeout(() => { canAllow.value = true; }, 500);
});
onBeforeUnmount(() => clearTimeout(timer));

function answer(allowed: boolean | null) {
  b.send({ type: "permissionAnswer", id: props.prompt.id, allowed, remember: remember.value });
}
</script>

<template>
  <div class="permission-layer" :style="paneStyle" @click.self="answer(null)">
    <section ref="panel" class="permission-prompt bubble-surface" role="dialog" tabindex="-1"
      :aria-labelledby="questionId" :aria-describedby="requesterId">
      <div class="permission-heading">
        <div class="permission-icon"><Icon :name="permission?.icon ?? 'externalApp'" :size="19" /></div>
        <div class="permission-source">
          <h2 :id="questionId">{{ b.t(permission?.question ?? "允许打开外部应用吗？") }}</h2>
          <p v-if="external" :id="requesterId">
            <bdi v-if="external.source">{{ external.source }}</bdi>
            <br v-if="external.source" />
            {{ b.t('链接协议：') }} <bdi>{{ external.scheme }}:</bdi>
            <br />
            {{ b.t('应用：') }} <bdi>{{ external.app ?? b.t('未识别到默认应用') }}</bdi>
          </p>
          <p v-else-if="'scope' in prompt" :id="requesterId">
            <bdi>{{ prompt.scope.requester }}</bdi>
            <template v-if="prompt.scope.requester !== prompt.scope.page">
              {{ b.t('嵌入在') }} <bdi>{{ prompt.scope.page }}</bdi>
            </template>
          </p>
        </div>
        <button class="icon-button permission-close" type="button" :aria-label="b.t(external ? '关闭' : '暂不处理')" :data-tooltip="b.t(external ? '关闭' : '暂不处理（Esc）')" @click="answer(null)">
          <Icon name="close" :size="13" />
        </button>
      </div>
      <label v-if="'scope' in prompt && prompt.canRemember" class="permission-remember">
        <input v-model="remember" type="checkbox" /> {{ b.t('记住对此网站的选择') }}
      </label>
      <div class="permission-actions">
        <small v-if="'scope' in prompt && prompt.waiting">{{ b.t('另有 {count} 个请求待处理', { count: prompt.waiting }) }}</small>
        <button type="button" @click="answer(false)">{{ b.t(external ? '取消' : '不允许') }}</button>
        <button type="button" class="permission-allow" :disabled="!canAllow" @click="answer(true)">{{ b.t(external ? '打开' : '允许') }}</button>
      </div>
    </section>
  </div>
</template>

<style scoped>
.permission-layer {
  --bubble-enter-y: -7px;
  --bubble-exit-y: -5px;
  position: fixed;
  z-index: 88;
  display: flex;
  justify-content: center;
  align-items: flex-start;
  padding: 10px;
}
.permission-prompt {
  box-sizing: border-box;
  width: min(100%, 380px);
  max-height: 100%;
  padding: 14px;
  overflow: auto;
  color: var(--ink);
  background: var(--panel);
  border: 1px solid var(--panel-edge);
  border-radius: var(--radius-panel);
  box-shadow: 0 6px 18px var(--panel-shadow);
  transform-origin: top center;
  outline: none;
}
.permission-heading { display: flex; align-items: flex-start; gap: 10px; }
.permission-icon {
  display: grid;
  flex: 0 0 34px;
  height: 34px;
  place-items: center;
  border-radius: 50%;
  color: var(--accent);
  background: var(--chosen);
}
.permission-source { flex: 1; min-width: 0; }
.permission-heading h2 { margin: 0; font-size: 14px; font-weight: 600; }
.permission-heading p { margin: 3px 0 0; color: var(--quiet); font-size: 12px; overflow-wrap: anywhere; }
.permission-close { flex: 0 0 auto; width: 24px; height: 24px; color: var(--quiet); }
.permission-remember { display: flex; align-items: center; gap: 7px; margin-top: 12px; font-size: 12px; }
.permission-remember input { margin: 0; accent-color: var(--accent); }
.permission-actions { display: flex; flex-wrap: wrap; justify-content: flex-end; align-items: center; gap: 7px; margin-top: 12px; }
.permission-actions small { margin-right: auto; color: var(--quiet); }
.permission-actions button {
  min-height: 30px;
  padding: 0 13px;
  border: 1px solid var(--panel-edge);
  border-radius: 7px;
  background: var(--control);
  color: var(--ink);
  font-weight: 550;
}
.permission-actions button:hover { background: var(--chosen); }
.permission-actions .permission-allow {
  background: var(--accent);
  color: light-dark(white, #17171a);
}
.permission-actions .permission-allow:hover { background: color-mix(in srgb, var(--accent), var(--ink) 12%); }
.permission-actions button:disabled { opacity: 0.55; }
</style>
