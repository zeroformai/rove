// Runs only in the "Rove Agent Page" world. The page cannot replace these
// helpers or the references that connect a snapshot to its DOM elements.
(params) => {
  const MAX_ELEMENTS = 100;
  const MAX_TEXT = 12000;
  const MAX_RECORDED_OPTIONS = 1024;
  const TEXT_INPUTS = new Set([
    "text", "search", "email", "tel", "url", "number",
    "date", "datetime-local", "month", "time", "week",
  ]);
  const CLICK_INPUTS = new Set(["button", "submit", "reset", "image", "checkbox", "radio"]);
  const ROLES = new Set(["button", "link", "checkbox", "radio", "switch", "menuitem", "tab", "option"]);
  const TARGETS = "a[href],button,input,textarea,select,summary,[contenteditable],[role]";
  const error = (code) => ({ error: code });

  function checkPage() {
    if (Date.now() >= params.expires) return "timeout";
    if (location.href !== params.url) return "page_changed";
    if (document.visibilityState !== "visible" && !(params.scope && params.minimized)) return "tab_not_visible";
    if (document.readyState === "loading" || !document.body) return "page_not_ready";
    // A minimized web desktop app can keep its iframe alive without a layout.
    // innerText would then return unrendered text, including hidden controls.
    if (window !== window.top && !document.documentElement.getClientRects().length) {
      return "frame_not_visible";
    }
    return null;
  }

  const initial = checkPage();
  if (initial) return error(initial);

  function scrollPosition() {
    const root = document.scrollingElement || document.documentElement;
    return {
      x: window.scrollX, y: window.scrollY,
      width: root.scrollWidth, height: root.scrollHeight,
      viewportWidth: document.documentElement.clientWidth,
      viewportHeight: document.documentElement.clientHeight,
    };
  }

  if (params.op === "scroll") {
    window.scrollBy({ left: params.dx, top: params.dy, behavior: "instant" });
    return { result: { scroll: scrollPosition() } };
  }

  function elementKind(element) {
    if (element instanceof HTMLInputElement) {
      if (TEXT_INPUTS.has(element.type) && !element.readOnly) return "text";
      return CLICK_INPUTS.has(element.type) ? "click" : null;
    }
    if (element instanceof HTMLTextAreaElement) return element.readOnly ? null : "text";
    if (element instanceof HTMLSelectElement) return "select";
    if (element.hasAttribute("contenteditable") && element.isContentEditable &&
        !element.parentElement?.isContentEditable) {
      return "editable";
    }
    if (["textbox", "searchbox"].includes(element.getAttribute("role"))) return "text";
    return element.matches("a[href],button,summary") || ROLES.has(element.getAttribute("role"))
      ? "click" : null;
  }

  function actionableKind(element) {
    if (!(element instanceof HTMLElement) || !element.isConnected) return null;
    const kind = elementKind(element);
    if (!kind || element.closest('[inert],[aria-hidden="true"],[aria-disabled="true"]') ||
        element.matches(":disabled") || !element.getClientRects().length ||
        !element.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true })) return null;
    return kind;
  }

  function normalizeLabel(value) {
    return value?.slice(0, 1024).replace(/\s+/g, " ").trim();
  }

  function referencedLabel(element) {
    const ids = element.getAttribute("aria-labelledby")?.trim();
    if (!ids) return "";
    return ids.split(/\s+/).map(id => document.getElementById(id)?.textContent || "").join(" ");
  }

  function describe(element, action) {
    const editable = action === "editable";
    const kind = editable ? "text" : action;
    const label = normalizeLabel(referencedLabel(element)) ||
      normalizeLabel(element.getAttribute("aria-label")) ||
      normalizeLabel(Array.from(element.labels || [], label => label.innerText).join(" ")) ||
      (kind === "click" && normalizeLabel(element.innerText)) ||
      normalizeLabel(element.getAttribute("placeholder")) ||
      normalizeLabel(element.getAttribute("alt")) ||
      (element instanceof HTMLInputElement && kind === "click" && normalizeLabel(element.getAttribute("value"))) ||
      normalizeLabel(element.getAttribute("title")) ||
      normalizeLabel(element.getAttribute("name")) ||
      (editable ? "contenteditable" : element.localName);
    const href = element instanceof HTMLAnchorElement ? element.href : "";
    const multiple = kind === "select" && element.multiple;
    return { kind, label: label.slice(0, 180).toWellFormed(), href, editable, multiple };
  }

  function describeOption(element) {
    return {
      element,
      label: element.label.slice(0, 180).toWellFormed(),
      value: element.value,
      disabled: element.matches(":disabled") || Boolean(element.closest("option[hidden],optgroup[hidden]")),
    };
  }

  function listOptions(entry) {
    if (snapshot.optionEntry !== entry) {
      snapshot.optionEntry = entry;
      snapshot.options = new Map();
    }
    const available = entry.element.options;
    const end = Math.min(params.offset + MAX_ELEMENTS, available.length);
    const options = [];
    for (let index = params.offset; index < end; index += 1) {
      const option = index + 1;
      const current = describeOption(available[index]);
      snapshot.options.delete(option);
      snapshot.options.set(option, current);
      if (snapshot.options.size > MAX_RECORDED_OPTIONS) {
        snapshot.options.delete(snapshot.options.keys().next().value);
      }
      options.push({ option, label: current.label, disabled: current.disabled, selected: current.element.selected });
    }
    return { multiple: entry.multiple, options, nextOffset: end < available.length ? end : null };
  }

  function selectOptions(entry) {
    if (!entry.multiple && params.options.length !== 1) return error("invalid_options");
    if (snapshot.optionEntry !== entry) return error("stale_option");
    const available = entry.element.options;
    const wanted = new Set();
    for (const option of params.options) {
      const previous = snapshot.options.get(option);
      const current = available[option - 1];
      if (!previous || current !== previous.element) return error("stale_option");
      const description = describeOption(current);
      if (description.label !== previous.label || description.value !== previous.value) {
        return error("stale_option");
      }
      if (description.disabled) return error("invalid_options");
      wanted.add(current);
    }
    let changed = false;
    if (entry.multiple) {
      for (const option of available) {
        const selected = wanted.has(option);
        if (option.selected !== selected) {
          option.selected = selected;
          changed = true;
        }
      }
    } else if (entry.element.selectedIndex !== params.options[0] - 1) {
      entry.element.selectedIndex = params.options[0] - 1;
      changed = true;
    }
    if (changed) dispatchEdit(entry.element);
    return { result: { applied: true, changed } };
  }

  function dispatchEdit(element) {
    element.dispatchEvent(new Event("input", { bubbles: true, composed: true }));
    element.dispatchEvent(new Event("change", { bubbles: true }));
  }

  function bounds(element) {
    const { x, y, width, height } = element.getBoundingClientRect();
    return { x, y, width, height };
  }

  function embeds() {
    const frames = [];
    for (const frame of document.querySelectorAll("iframe,frame")) {
      if (!frame.getClientRects().length) continue;
      const title = frame.getAttribute("title") || frame.getAttribute("name") || "";
      const url = frame.hasAttribute("srcdoc") ? "about:srcdoc" : frame.src || "about:blank";
      frames.push({
        title: title.slice(0, 180).toWellFormed(),
        url: /^(https?:|about:blank$|about:srcdoc$)/i.test(url) && url.length <= 512 ? url : null,
        bounds: bounds(frame),
      });
      if (frames.length === 32) break;
    }
    return frames;
  }

  function focusAllowed(element) {
    return element && !element.matches("iframe,frame,input[type=password],input[type=file]");
  }

  if (params.op === "snapshot") {
    const entries = [];
    let skipped = 0;
    let nextOffset = null;
    for (const element of document.querySelectorAll(TARGETS)) {
      const kind = actionableKind(element);
      if (!kind) continue;
      if (skipped < params.offset) {
        skipped += 1;
        continue;
      }
      if (entries.length === MAX_ELEMENTS) {
        nextOffset = params.offset + MAX_ELEMENTS;
        break;
      }
      entries.push({ element, ...describe(element, kind) });
    }

    if (!globalThis.__roveAgentPageSnapshot) {
      addEventListener("pagehide", () => { globalThis.__roveAgentPageSnapshot = null; }, { once: true });
    }
    globalThis.__roveAgentPageSnapshot = { token: params.snapshot, url: location.href, scope: params.scope, entries };
    const text = getComputedStyle(document.body).display === "none" ? "" : document.body.innerText;
    return { result: {
      url: location.href,
      title: document.title.slice(0, 256).toWellFormed(),
      text: text.slice(0, MAX_TEXT).toWellFormed(),
      textTruncated: text.length > MAX_TEXT,
      snapshot: params.snapshot,
      elements: entries.map(({ element, kind, label, multiple }, index) => ({
        element: index + 1, kind, label, bounds: bounds(element), ...(kind === "select" ? { multiple } : {}),
      })),
      embeds: embeds(),
      nextOffset,
      scroll: scrollPosition(),
    } };
  }

  const snapshot = globalThis.__roveAgentPageSnapshot;
  if (!snapshot || snapshot.token !== params.snapshot || snapshot.url !== location.href || snapshot.scope !== params.scope) {
    return error("stale_snapshot");
  }
  if (params.op === "pointer") {
    const { viewportWidth, viewportHeight } = scrollPosition();
    if (!params.points.every(([x, y]) => x >= 0 && x < viewportWidth && y >= 0 && y < viewportHeight)) {
      return error("pointer_outside_viewport");
    }
    if (params.pressCount) globalThis.__roveActivity?.press(params.scope, params.pressCount);
    return { result: {} };
  }
  if (params.op === "key" && params.element == null) {
    return focusAllowed(document.activeElement) ? { result: {} } : error("focus_rejected");
  }
  const entry = snapshot.entries[params.element - 1];
  if (!entry) return error("element_not_found");
  const expected = { click: "click", fill: "text", options: "select", select: "select" };
  if (params.op !== "key" && entry.kind !== expected[params.op]) return error("unsupported_element");
  const { element } = entry;

  function checkElement() {
    const page = checkPage();
    if (page) return page;
    const kind = actionableKind(element);
    if (!kind) return "stale_element";
    const current = describe(element, kind);
    return current.kind === entry.kind && current.label === entry.label && current.href === entry.href &&
        current.editable === entry.editable && current.multiple === entry.multiple
      ? null : "stale_element";
  }

  let issue = checkElement();
  if (issue) return error(issue);
  if (params.op === "options") return { result: listOptions(entry) };
  element.scrollIntoView({ behavior: "instant", block: "nearest", inline: "nearest" });
  if (params.prepare) {
    issue = checkElement();
    if (issue) return error(issue === "tab_not_visible" ? "page_changed" : issue);
    return globalThis.__roveActivity.move(element).then(() => ({ result: {} }));
  }
  if (params.op !== "click") element.focus({ preventScroll: true });
  issue = checkElement();
  // Scrolling or focusing can trigger page handlers. Never signal a retryable
  // visibility failure to MCP once either of those effects has occurred.
  if (params.scope && issue === "tab_not_visible") return error("page_changed");
  if (issue) return error(issue);

  if (params.op === "key") {
    const active = document.activeElement;
    return focusAllowed(active) && (element === active || element.contains(active))
      ? { result: {} } : error("focus_rejected");
  } else if (params.op === "fill") {
    if (!focusAllowed(document.activeElement) ||
        !(element === document.activeElement || element.contains(document.activeElement))) {
      return error("focus_rejected");
    }
    if (entry.editable) {
      const selection = document.getSelection();
      if (!selection || !element.contains(document.activeElement)) return error("edit_rejected");
      const range = document.createRange();
      range.selectNodeContents(element);
      selection.removeAllRanges();
      selection.addRange(range);
    }
    return { result: { nativeInput: true } };
  } else if (params.op === "click") {
    globalThis.__roveActivity?.press(params.scope);
    HTMLElement.prototype.click.call(element);
  } else if (params.op === "select") {
    return selectOptions(entry);
  } else if (entry.editable) {
    const selection = document.getSelection();
    if (!selection || !element.contains(document.activeElement)) return error("edit_rejected");
    const range = document.createRange();
    range.selectNodeContents(element);
    selection.removeAllRanges();
    selection.addRange(range);
  } else if (element instanceof HTMLInputElement || element instanceof HTMLTextAreaElement) {
    const prototype = element instanceof HTMLTextAreaElement
      ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
    // The native setter lets framework input listeners see the change.
    Object.getOwnPropertyDescriptor(prototype, "value").set.call(element, params.text);
    dispatchEdit(element);
  } else {
    // ARIA textboxes backed by custom editors often only react to trusted keys.
    return { result: { nativeInput: true } };
  }
  return { result: { applied: true } };
}
