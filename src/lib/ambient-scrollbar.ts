import { onMounted, onScopeDispose } from "vue";

const IDLE_MS = 900;

export function useAmbientScrollbar(idle = IDLE_MS) {
  const timers = new Map<Element, ReturnType<typeof setTimeout>>();
  let ready = false;
  let frame = 0;

  onMounted(() => {
    frame = requestAnimationFrame(() => {
      ready = true;
    });
  });
  onScopeDispose(() => {
    cancelAnimationFrame(frame);
    for (const [target, timer] of timers) {
      clearTimeout(timer);
      target.classList.remove("scrolling");
    }
    timers.clear();
  });

  return (event: Event) => {
    if (!ready) return;
    const target = event.target;
    if (!(target instanceof Element)) return;
    target.classList.add("scrolling");
    const previous = timers.get(target);
    if (previous) clearTimeout(previous);
    timers.set(target, setTimeout(() => {
      target.classList.remove("scrolling");
      timers.delete(target);
    }, idle));
  };
}
