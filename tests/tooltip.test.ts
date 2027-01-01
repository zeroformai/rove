import { expect, test } from "vitest";
import { tooltipParts } from "../src/lib/tooltip";

test("renders parenthesized shortcuts as kbd parts without parentheses", () => {
  expect(tooltipParts("后退 (Alt + ←)")).toEqual([
    { kind: "text", text: "后退 " },
    { kind: "kbd", text: "Alt + ←" },
  ]);
  expect(tooltipParts("暂不处理（Esc）")).toEqual([
    { kind: "text", text: "暂不处理 " },
    { kind: "kbd", text: "Esc" },
  ]);
  expect(tooltipParts("上一个匹配 (Shift+Enter)")).toEqual([
    { kind: "text", text: "上一个匹配 " },
    { kind: "kbd", text: "Shift+Enter" },
  ]);
});

test("renders shortcut-only tooltips as kbd and leaves ordinary text intact", () => {
  expect(tooltipParts("Esc")).toEqual([{ kind: "kbd", text: "Esc" }]);
  expect(tooltipParts("卸载网页（保留常用网站）")).toEqual([
    { kind: "text", text: "卸载网页（保留常用网站）" },
  ]);
  expect(tooltipParts("https://example.com/path_(1)")).toEqual([
    { kind: "text", text: "https://example.com/path_(1)" },
  ]);
});
