({ scope, activity, reduce, language }) => {
  // Kept in WebView2's isolated world. Never insert agent text into the
  // document's light DOM, page snapshots or an HTML string.
  const previous = globalThis.__roveActivity;
  if (previous?.update(scope, activity)) return;
  previous?.close();

  const host = document.createElement("div");
  host.inert = true;
  host.setAttribute("aria-hidden", "true");
  host.style.cssText = "all:initial!important;position:fixed!important;inset:0!important;z-index:2147483647!important;pointer-events:none!important;overflow:hidden!important";
  const root = host.attachShadow({ mode: "closed" });
  const sheet = new CSSStyleSheet();
  sheet.replaceSync(`
    * { pointer-events:none; user-select:none; box-sizing:border-box; font:500 13px/20px "Segoe UI", "Microsoft YaHei", sans-serif }
    aside { position:absolute; top:24px; left:50%; transform:translateX(-50%); max-width:95%;
      border-radius:16px; padding:12px 23px; color:white; background:#007aff; font-size:15px;
      text-align:center; box-shadow:0 6px 26px #007aff99,0 2px 6px #0055af38 }
    main { position:absolute; left:0; top:0; will-change:transform }
    svg { position:absolute; left:0; top:0; filter:drop-shadow(0 1px 9px #007aff); transform-origin:0 0 }
    section { position:absolute; width:max-content; max-width:min(260px,70vw); filter:drop-shadow(0 3px 12px #14253d35) }
    span { display:block; width:fit-content; max-width:100%; border-radius:6px; padding:0 6px;
      background:#007aff; color:white; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; unicode-bidi:plaintext }
    .activity { position:relative; width:fit-content; max-width:100%; padding:3px 9px }
    .backdrop { position:absolute; inset:0; border-radius:8px; background:white }
    .step { position:relative; color:#586171; overflow:hidden; overflow-wrap:anywhere; unicode-bidi:plaintext;
      display:-webkit-box; -webkit-line-clamp:3; -webkit-box-orient:vertical; mask-size:250% 100% }
  `);
  root.adoptedStyleSheets = [sheet];
  const make = (tag, parent) => parent.appendChild(document.createElement(tag));
  const banner = make("aside", root);
  banner.textContent = language === "en" ? "Agent is using this tab · Esc to cancel"
    : language === "zh-TW" ? "Agent 正在使用此分頁 · 按 Esc 取消" : "Agent 正在使用此标签页 · 按 Esc 取消";
  const cursor = make("main", root);
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("width", "32");
  svg.setAttribute("height", "32");
  const arrow = document.createElementNS(svg.namespaceURI, "path");
  arrow.setAttribute("d", [
    "M1.3 4.3 C.5 2.1 2.1 .5 4.3 1.3",
    "L24.8 9 C27 9.8 27 11.6 24.8 12.2",
    "L17 14.4 Q15 15 14.4 17",
    "L12.2 24.8 C11.6 27 9.8 27 9 24.8 Z",
  ].join(" "));
  arrow.setAttribute("fill", "#23272d");
  arrow.setAttribute("stroke", "white");
  arrow.setAttribute("stroke-width", "2");
  svg.append(arrow);
  cursor.append(svg);
  const labels = make("section", cursor);
  const name = make("span", labels);
  const bubble = make("div", labels);
  bubble.className = "activity";
  const backdrop = make("div", bubble);
  backdrop.className = "backdrop";
  const action = make("div", bubble);
  action.className = "step";
  document.documentElement.append(host);

  let x = innerWidth * .45, y = innerHeight * .48, timer;
  const transform = (x, y) => `translate3d(${x}px,${y}px,0)`;
  function place() {
    x = Math.max(0, Math.min(x, innerWidth - 1));
    y = Math.max(0, Math.min(y, innerHeight - 1));
    cursor.style.transform = transform(x, y);
    const w = labels.offsetWidth, h = labels.offsetHeight;
    labels.style.left = (x + 28 + w < innerWidth ? 22 : Math.max(6 - x, -w - 8)) + "px";
    labels.style.top = (y + 26 + h < innerHeight ? 20 : Math.max(6 - y, -h - 8)) + "px";
  }
  // Page pointer events also come from the user. Only Agent commands signal a press.
  let pressing;
  function press(id, count = 1) {
    if (id !== scope || !host.isConnected || reduce || matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    pressing?.cancel();
    pressing = svg.animate([
      { transform: "scale(1)", easing: "cubic-bezier(.23,1,.32,1)" },
      { transform: "scale(.84)", easing: "cubic-bezier(.23,1,.32,1)" },
      { transform: "scale(1)" },
    ], { duration: 210, iterations: count });
  }
  function close(id = scope) {
    if (id !== scope) return;
    pressing?.cancel();
    fade?.cancel();
    resize?.cancel();
    clearTimeout(timer);
    window.removeEventListener("resize", place);
    window.removeEventListener("pagehide", onHide);
    host.remove();
    delete globalThis.__roveActivity;
  }
  const onHide = () => close();
  async function pauseForCapture(id) {
    if (id !== scope || !host.isConnected) return false;
    host.style.setProperty("visibility", "hidden", "important");
    // Wait for a paint, but don't stall when minimized WebViews suspend frames.
    await Promise.race([
      new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve()))),
      new Promise(resolve => setTimeout(resolve, 120)),
    ]);
    return true;
  }
  let latest, fade, resize;
  function replaceStep() {
    // Size the background independently so the new text wraps only once.
    const before = bubble.getBoundingClientRect();
    action.textContent = latest;
    place();
    const after = bubble.getBoundingClientRect();
    if (before.width === after.width && before.height === after.height) return 0;
    resize = backdrop.animate([
      { width: before.width + "px", height: before.height + "px" },
      { width: after.width + "px", height: after.height + "px" },
    ], { duration: 190, easing: "cubic-bezier(.23,1,.32,1)" });
    // Give extra lines room to appear inside the growing background.
    return after.height > before.height ? 80 : 0;
  }
  function sweep(entering, delay = 0) {
    action.style.maskImage = entering
      ? "linear-gradient(to right, black 40%, transparent 60%)"
      : "linear-gradient(to right, transparent 40%, black 60%)";
    fade = action.animate({ maskPosition: ["100% 0%", "0% 0%"] },
      { duration: entering ? 210 : 150, delay, fill: "both" });
    fade.onfinish = event => {
      if (event.target !== fade) return;
      fade.cancel();
      fade = null;
      action.style.maskImage = "";
      if (entering) {
        if (latest !== action.textContent) sweep(false);
      } else {
        const lead = replaceStep();
        sweep(true, lead);
      }
    };
  }
  function update(id, info) {
    if (id !== scope || !host.isConnected) return false;
    host.style.removeProperty("visibility");
    name.textContent = info.agent;
    latest = info.action ?? "";
    if (reduce || matchMedia("(prefers-reduced-motion: reduce)").matches || !action.textContent) {
      fade?.cancel();
      resize?.cancel();
      fade = null;
      action.style.maskImage = "";
      action.textContent = latest;
    } else if (!fade && latest !== action.textContent) {
      sweep(false);
    }
    clearTimeout(timer);
    timer = setTimeout(close, 15000);
    place();
    return true;
  }
  async function move(element) {
    const rect = element.getBoundingClientRect();
    const startX = x, startY = y;
    x = (Math.max(0, rect.left) + Math.min(innerWidth, rect.right)) / 2;
    y = (Math.max(0, rect.top) + Math.min(innerHeight, rect.bottom)) / 2;
    place();
    const dx = x - startX, dy = y - startY;
    const distance = Math.hypot(dx, dy);
    if (reduce || matchMedia("(prefers-reduced-motion: reduce)").matches || distance < 3) return;
    // Sample once per flight. Opposing offsets give a gentle S-shaped path.
    const spread = Math.min(.19, 80 / distance) * Math.min(1, distance / 180);
    const side = Math.random() < .5 ? -1 : 1;
    function control(t, direction) {
      const offset = direction * spread * (.35 + .65 * Math.random());
      return {
        x: Math.max(0, Math.min(innerWidth - 1, startX + dx * t + dy * offset)),
        y: Math.max(0, Math.min(innerHeight - 1, startY + dy * t - dx * offset)),
      };
    }
    const first = control(1 / 3, side);
    const second = control(2 / 3, Math.random() < .25 ? -side : side);
    const frames = Array.from({ length: 25 }, (_, i) => {
      const t = i / 24, u = 1 - t;
      const cubic = (a, b, c, d) => u ** 3 * a + 3 * u * t * (u * b + t * c) + t ** 3 * d;
      return { transform: transform(cubic(startX, first.x, second.x, x), cubic(startY, first.y, second.y, y)) };
    });
    const duration = Math.min(480, 180 + distance * .32);
    const flight = cursor.animate(frames, { duration, easing: "cubic-bezier(.32,0,.42,1)" });
    // Let the tail lag behind the tip on launch, then swing back as the cursor brakes.
    const tilt = 18 * (dx - dy) / (Math.SQRT2 * Math.max(distance, 240));
    const lean = svg.animate([
      { rotate: "0deg", easing: "cubic-bezier(.3,0,.5,1)" },
      { rotate: tilt + "deg", offset: .26, easing: "ease-in-out" },
      { rotate: -tilt * .4 + "deg", offset: .68, easing: "ease-in-out" },
      { rotate: "0deg" },
    ], { duration });
    // A hidden or minimized WebView may suspend animation frames.
    await Promise.race([flight.finished.catch(() => {}), new Promise(resolve => setTimeout(resolve, duration + 80))]);
    flight.cancel();
    lean.cancel();
  }
  window.addEventListener("resize", place);
  window.addEventListener("pagehide", onHide);
  globalThis.__roveActivity = { update, close, move, press, pauseForCapture };
  update(scope, activity);
}
