<script setup lang="ts">
import { computed, nextTick, ref, useTemplateRef, watch } from "vue";
import { useBrowser } from "../../stores/browser";
import Icon from "../common/Icon.vue";

const b = useBrowser();
const content = useTemplateRef<HTMLDivElement>("content");
// Measure the natural content height independently of the animated wrapper.
watch(content, (el, _, onCleanup) => {
  if (!el) return;
  const wrapper = el.parentElement!;
  const observer = new ResizeObserver(([entry]) => {
    wrapper.style.height = `${entry.borderBoxSize[0].blockSize}px`;
  });
  observer.observe(el, { box: "border-box" });
  onCleanup(() => observer.disconnect());
});
const showCurrent = ref(false);
const ring = useTemplateRef<SVGSVGElement>("ring");
const legs = " L8 14 L17 5";
const check = "M3 9" + legs;
const reduced = matchMedia("(prefers-reduced-motion: reduce)");

// Continue clockwise from the visible dash, then curve into the first downstroke.
function checkTrail(svg: SVGSVGElement, arc: Element) {
  const style = getComputedStyle(arc);
  const turn = 2 * Math.PI;
  const span = (parseFloat(style.strokeDasharray) - parseFloat(style.strokeDashoffset)) / 100 * turn;
  const matrix = new DOMMatrix(getComputedStyle(svg).transform);
  const start = Math.atan2(matrix.b, matrix.a);
  const join = 5 * Math.PI / 6;
  const sweep = span + (join - start - span + 2 * turn) % turn;
  const point = (a: number) => `${10 + 9 * Math.cos(a)} ${10 + 9 * Math.sin(a)}`;
  // The visible dash plus its remaining travel can exceed a full circle.
  let d = `M${point(start)}`;
  for (let a = Math.PI; a < sweep; a += Math.PI) d += ` A9 9 0 0 1 ${point(start + a)}`;
  d += ` A9 9 0 0 1 ${point(join)} C0.6 11.72 1.3 7.3 3 9`;
  return { d, visible: span * 9 };
}

const animateCheckmark = computed(() => b.animationOn("updateCheckmark") && !b.settings.reduceMotion);
watch([showCurrent, animateCheckmark], async ([current, enabled], [wasCurrent], onCleanup) => {
  if (!current || wasCurrent || !enabled || reduced.matches) return;
  const svg = ring.value;
  const arc = svg?.querySelector(".indeterminate");
  const trail = svg && arc ? checkTrail(svg, arc) : undefined;
  await nextTick();
  const path = ring.value?.querySelector("path");
  if (!path || !showCurrent.value || !animateCheckmark.value || reduced.matches) return;

  const checkLength = path.getTotalLength();
  if (trail) path.setAttribute("d", trail.d + legs);
  const total = path.getTotalLength();
  const entry = total - checkLength;
  const elbow = entry + Math.hypot(5, 5);
  const visible = trail?.visible ?? 0;
  const approach = (entry - visible) * 9;
  const duration = approach + 360;
  // Slide one dash along a fixed path. Its tail settles at the start of
  // the check as its tip rounds the elbow and draws the longer upstroke.
  const stroke = (tail: number, tip: number) => ({
    strokeDasharray: `${tip - tail}px ${total + 1}px`,
    strokeDashoffset: `${-tail}px`,
  });
  const draw = path.animate([
    { ...stroke(0, visible), offset: 0, easing: "cubic-bezier(.3,.32,.6,.8)" },
    ...(trail ? [{ ...stroke(entry - 5, entry), offset: approach / duration, easing: "ease-out" }] : []),
    { ...stroke(entry, elbow), offset: (approach + 130) / duration, easing: "cubic-bezier(.32,.08,.24,1)" },
    { ...stroke(entry, total), offset: 1 },
  ], { duration, fill: "both" });
  const finish = () => {
    reduced.removeEventListener("change", finish);
    path.setAttribute("d", check);
    draw.cancel();
  };
  reduced.addEventListener("change", finish);
  draw.onfinish = finish;
  onCleanup(finish);
});
watch(() => b.updateStatus, ({ phase }, _, onCleanup) => {
  showCurrent.value = phase === "current" || phase === "ahead";
  if (!showCurrent.value) return;
  const timer = window.setTimeout(() => { showCurrent.value = false; }, 3000);
  onCleanup(() => window.clearTimeout(timer));
});
const offer = computed(() => b.updateStatus.phase === "ready" ? b.updateStatus.offerId : undefined);
// Native reports bytes instead of a percentage when the total is unknown.
const progress = computed(() => b.updateStatus.phase === "downloading"
  ? b.updateStatus.message.match(/[（(]([\d.]+\s*(?:%|[KMGT]?B))[）)]/i)?.[1]
  : undefined);
const percent = computed(() => progress.value?.endsWith("%") ? parseFloat(progress.value) : undefined);
const label = computed(() => {
  const { phase, message } = b.updateStatus;
  if (showCurrent.value) return b.t("已是最新版本");
  if (phase === "checking") return b.t("正在检查更新…");
  if (phase === "downloading") {
    return b.t("正在下载更新") + (progress.value ? ` (${progress.value})` : "…");
  }
  if (offer.value) return b.t("更新已下载");
  if (b.updating) return b.message(message);
  return "";
});
</script>

<template>
  <Transition name="sidebar-card" :css="b.animationOn('updateNotice')">
    <div v-if="label" class="sidebar-card-slot">
      <div class="update-notice">
        <div ref="content" class="update-content" aria-live="polite" :data-tooltip="b.message(b.updateStatus.message)">
          <Icon v-if="offer" name="reload" :size="20" />
          <svg v-else ref="ring" class="update-ring" :class="{ complete: showCurrent }" viewBox="0 0 20 20"
            :role="percent == null ? undefined : 'progressbar'" :aria-hidden="percent == null"
            :aria-label="b.t('正在下载更新')" :aria-valuenow="percent">
            <path v-if="showCurrent" :d="check" stroke-linecap="round" stroke-linejoin="round" />
            <template v-else>
              <circle cx="10" cy="10" r="9" :opacity="percent == null ? 0 : 0.2" />
              <circle cx="10" cy="10" r="9" pathLength="100" stroke-dasharray="100" :class="{ indeterminate: percent == null }"
                stroke-linecap="round" :stroke-dashoffset="100 - (percent ?? 75)" />
            </template>
          </svg>
          <div class="copy">
            <div>{{ label }}</div>
            <small v-if="offer">{{ b.t("重启以应用更新") }}</small>
          </div>
          <button v-if="b.canCancelUpdate" type="button" class="cancel-update" :aria-label="b.t('取消')" :data-tooltip="b.t('取消')" @click="b.cancelUpdate()">
            <Icon name="close" :size="15" />
          </button>
          <button v-if="offer" type="button" @click="b.installUpdate(offer)">{{ b.t("重启") }}</button>
        </div>
      </div>
    </div>
  </Transition>
</template>

<style scoped>
.update-notice {
  overflow: clip;
  border-radius: var(--radius-field);
  background: color-mix(in srgb, var(--panel) 96%, var(--frame));
}
.update-content {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 11px 14px;
  color: var(--ink);
  font-size: 14px;
  line-height: 18px;
}
.update-content > svg { color: var(--accent); }
.copy { flex: 1; min-width: 0; }
.copy > div { overflow-wrap: anywhere; }
small { display: block; opacity: .68; font-size: 11px; line-height: 14px; }
button {
  flex: none;
  padding: 5px 10px;
  border-radius: 6px;
  color: var(--surface);
  background: var(--accent);
}
button:hover { background: color-mix(in srgb, var(--accent) 90%, var(--ink)); }
.cancel-update {
  display: grid;
  place-items: center;
  padding: 5px;
  color: var(--ink);
  background: transparent;
}
.cancel-update:hover { background: color-mix(in srgb, var(--ink) 10%, transparent); }
.update-ring {
  flex: none;
  width: 18px;
  height: 18px;
  fill: none;
  stroke: currentColor;
  stroke-width: 1.6;
}
@media (prefers-reduced-motion: no-preference) {
  :global(:root:not([data-reduce-motion="true"]) .update-notice) {
    transition: height var(--motion-standard) var(--ease-out);
  }
  .update-ring:not(.complete) { animation: spin .65s linear infinite; }
  .update-ring .indeterminate { animation: stretch 1.2s ease-in-out infinite; }
  .update-ring circle { transition: stroke-dashoffset 280ms var(--ease-out), opacity 200ms ease-out; }
}
@keyframes spin { to { transform: rotate(360deg); } }
@keyframes stretch {
  0%, 100% { stroke-dasharray: 40 100; }
  50% { stroke-dasharray: 100 100; }
}
</style>
