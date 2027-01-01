// WebView2 cannot theme its overscroll arrow. Claim only cancellable back
// swipes, leaving forward navigation and other input to the WebView.
(() => {
  if (window !== window.top) return;
  const reduced = matchMedia('(prefers-reduced-motion: reduce)');
  const back = history.back.bind(history);
  const threshold = 160;
  let enabled = false, edge, arrow, release, cleanup;
  let travel = 0, lastWheel = -Infinity, blocked = false, packets = 0;

  // A scrollable ancestor gets the entire gesture, even if inertia reaches its edge.
  function canPull(path) {
    for (const node of path) {
      if (!(node instanceof Element)) continue;
      const root = node === document.scrollingElement || node === document.documentElement;
      const style = getComputedStyle(node);
      if (!root && !['auto', 'scroll', 'overlay'].includes(style.overflowX)) continue;
      if (style.overscrollBehaviorX && style.overscrollBehaviorX !== 'auto') return false;
      const range = node.scrollWidth - node.clientWidth;
      const left = style.direction === 'rtl' ? -range : 0;
      if (range > 0 && node.scrollLeft > left + 1) return false;
    }
    return true;
  }

  function clear() {
    clearTimeout(release);
    clearTimeout(cleanup);
    edge?.remove();
    edge = arrow = undefined;
    travel = packets = 0;
    blocked = true;
  }

  function settle(commit) {
    clearTimeout(release);
    blocked = true;
    travel = packets = 0;
    if (!edge) return;
    edge.style.transitionDuration = '180ms';
    edge.style.opacity = '0';
    edge.style.transform = commit ? 'translateX(0)' : 'translateX(-36%)';
    arrow.style.transitionDuration = '160ms';
    arrow.style.transform = commit ? 'scale(1.08)' : 'scale(.78)';
    cleanup = setTimeout(clear, 200);
    if (commit) back();
  }

  function mount() {
    edge = document.createElement('div');
    edge.setAttribute('aria-hidden', 'true');
    edge.style.cssText =
      'all:initial;position:fixed;inset:0 auto 0 0;width:clamp(108px,24vw,152px);z-index:2147483647;' +
      'pointer-events:none;opacity:0;transform:translateX(-36%);' +
      'background:rgba(255,255,255,.095);-webkit-backdrop-filter:blur(8px);backdrop-filter:blur(8px);' +
      'mask-image:linear-gradient(to right,#000 28%,#000e 42%,#0006 66%,transparent);' +
      'transition:opacity 64ms ease-out,transform 64ms ease-out';
    // Keep site SVG rules out of the indicator. The arrow stays sharp above the blurred page.
    const shadow = edge.attachShadow({ mode: 'open' });
    arrow = document.createElement('div');
    arrow.style.cssText =
      'position:absolute;top:50%;left:27%;margin:-19px;display:grid;place-items:center;' +
      'width:38px;height:38px;border-radius:50%;color:#25272c;background:rgba(255,255,255,.78);' +
      'box-shadow:inset 0 0 0 1px #ffffff80,0 2px 12px #0002,0 1px 3px #0001;' +
      'transform:scale(.78);transition:transform 100ms ease-out,background 100ms,color 100ms';
    const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    svg.setAttribute('viewBox', '0 0 24 24');
    svg.setAttribute('width', '23');
    svg.setAttribute('height', '23');
    const path = document.createElementNS(svg.namespaceURI, 'path');
    path.setAttribute('d', 'M19.5 12H4.5m6.5-6.5L4.5 12l6.5 6.5');
    path.setAttribute('fill', 'none');
    path.setAttribute('stroke', 'currentColor');
    path.setAttribute('stroke-width', '2');
    path.setAttribute('stroke-linecap', 'round');
    path.setAttribute('stroke-linejoin', 'round');
    svg.append(path);
    arrow.append(svg);
    shadow.append(arrow);
    document.documentElement.append(edge);
    // Establish the transition's starting values before the first wheel update.
    getComputedStyle(edge).opacity;
  }

  function ready() {
    // A single horizontal wheel notch must never navigate.
    return packets >= 2 && travel >= threshold;
  }

  function wheel(event) {
    if (!event.isTrusted || document.hidden) return;
    const { deltaX: dx, deltaY: dy } = event;
    const start = event.timeStamp - lastWheel > 250;
    lastWheel = event.timeStamp;
    if (start) {
      if (edge) clear();
      blocked = false;
      travel = packets = 0;
    }
    if (blocked) return;
    if (!event.cancelable || event.defaultPrevented || event.deltaMode !== 0 || event.ctrlKey ||
        event.metaKey || event.altKey || event.shiftKey || Math.abs(dx) <= Math.abs(dy) ||
        (start && (dx >= 0 || !canPull(event.composedPath())))) {
      settle(false);
      return;
    }
    event.preventDefault();
    travel = Math.max(0, Math.min(threshold * 1.5, travel - dx));
    if (dx < 0) packets++;
    if (dx > 0 && travel < 8) return settle(false);
    clearTimeout(cleanup);
    clearTimeout(release);
    release = setTimeout(() => settle(ready()), 120);
    if (travel < 8) return;
    if (!edge) mount();
    const progress = 1 - Math.exp(-travel / 65);
    edge.style.transitionDuration = '64ms';
    edge.style.opacity = String(progress);
    edge.style.transform = `translateX(${(progress - 1) * 36}%)`;
    arrow.style.transitionDuration = '100ms';
    arrow.style.transform = `scale(${ready() ? 1 : .76 + .16 * progress})`;
    arrow.style.background = ready() ? '#27292f' : 'rgba(255,255,255,.78)';
    arrow.style.color = ready() ? 'white' : '#25272c';
  }

  function sync() {
    if (enabled && !reduced.matches) addEventListener('wheel', wheel, { passive: false });
    else {
      removeEventListener('wheel', wheel);
      clear();
    }
  }
  addEventListener('__rove_page_motion', event => {
    enabled = event.detail?.back === true && !event.detail.reduce;
    sync();
  });
  reduced.addEventListener('change', sync);
  for (const type of ['pagehide', 'blur', 'popstate', 'pointerdown', 'keydown']) {
    addEventListener(type, clear);
  }
  document.addEventListener('visibilitychange', clear);
})();
