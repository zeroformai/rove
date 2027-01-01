export interface TooltipPart {
  kind: "text" | "kbd";
  text: string;
}

const MODIFIER = /^(?:Ctrl|Control|Alt|Shift|Meta|Win|Cmd|⌘|⌥|⌃|⇧)$/;
const KEY = /^(?:Esc(?:ape)?|Enter|Tab|Space|Backspace|Delete|Home|End|PageUp|PageDown|F(?:[1-9]|1[0-2])|←|↑|→|↓|[A-Za-z0-9]|[,./\\`\[\]'=;\-])$/;
const NAMED_KEY = /^(?:Esc(?:ape)?|Enter|Tab|Space|Backspace|Delete|Home|End|PageUp|PageDown|F(?:[1-9]|1[0-2])|←|↑|→|↓)$/;

function isShortcutText(value: string) {
  const parts = value.trim().split(/\s*\+\s*/);
  if (!parts.length || parts.some((part) => !part)) return false;
  if (parts.length === 1) return NAMED_KEY.test(parts[0]!);
  return parts.some((part) => MODIFIER.test(part)) && parts.every((part) => MODIFIER.test(part) || KEY.test(part));
}

export function tooltipParts(value: string): TooltipPart[] {
  const parts: TooltipPart[] = [];
  const parenthesized = /[（(]([^（）()\n]+)[）)]/g;
  let last = 0;

  for (const match of value.matchAll(parenthesized)) {
    const shortcut = match[1]!.trim();
    if (!isShortcutText(shortcut)) continue;
    const before = value.slice(last, match.index!).replace(/[ \t]+$/, "");
    if (before) parts.push({ kind: "text", text: before });
    parts.push({ kind: "kbd", text: shortcut });
    last = match.index! + match[0].length;
  }

  const tail = value.slice(last).replace(/^[ \t]+/, "");
  if (tail) parts.push({ kind: "text", text: tail });

  if (!parts.some((part) => part.kind === "kbd")) {
    const trimmed = value.trim();
    return isShortcutText(trimmed)
      ? [{ kind: "kbd", text: trimmed }]
      : [{ kind: "text", text: value }];
  }

  for (let index = 0; index < parts.length; index++) {
    if (parts[index]!.kind !== "kbd") continue;
    const before = parts[index - 1];
    if (before?.kind === "text" && !/\s$/.test(before.text)) before.text += " ";
    const after = parts[index + 1];
    if (after?.kind === "text" && !/^\s/.test(after.text)) after.text = " " + after.text;
  }
  return parts;
}
