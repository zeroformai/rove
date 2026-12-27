// Custom emoji search adapted from Zigzag's icon picker. Copyright 2026
// Zigao Wang, Apache-2.0. Names come from Unicode emoji-test.
import rawEmoji from "./emoji-index.json" with { type: "json" };

export interface EmojiEntry {
  emoji: string;
  name: string;
  words: string[];
  keywords: string[];
}
export type FieldState =
  | { type: "empty" }
  | { type: "emoji"; emoji: string }
  | { type: "search"; text: string };

// IDs are stored in the session. Keep the SVG modules out of the startup bundle.
export const SPACE_ICONS = [
  { id: "kubai:star", label: "星", color: "#e5a113", keywords: "favorite 收藏" },
  { id: "kubai:heart", label: "心", color: "#ed527a", keywords: "love 喜欢" },
  { id: "kubai:zap", label: "闪电", color: "#f0a111", keywords: "lightning" },
  { id: "kubai:flame", label: "火焰", color: "#f65a36", keywords: "fire" },
  { id: "kubai:leaf", label: "叶子", color: "#42ab62", keywords: "nature 自然" },
  { id: "kubai:moon", label: "月亮", color: "#8373dd", keywords: "night 夜晚" },
  { id: "kubai:sun", label: "太阳", color: "#f0a111", keywords: "weather 天气" },
  { id: "kubai:sparkles", label: "闪光", color: "#9961e5", keywords: "magic" },
  { id: "kubai:home", label: "家", color: "#e67d46", keywords: "house" },
  { id: "kubai:briefcase", label: "公文包", color: "#b5794e", keywords: "work job office 工作" },
  { id: "kubai:building", label: "建筑", color: "#5982bf", keywords: "office 公司" },
  { id: "kubai:graduation-cap", label: "学业", color: "#546ad2", keywords: "study school university 学习 学校" },
  { id: "kubai:book", label: "书", color: "#3981e2", keywords: "read 阅读" },
  { id: "kubai:bookmark", label: "书签", color: "#e95268", keywords: "favorite 收藏" },
  { id: "kubai:newspaper", label: "报纸", color: "#7487a2", keywords: "news 新闻" },
  { id: "kubai:lightbulb", label: "点子", color: "#e5a113", keywords: "idea 灵感" },
  { id: "kubai:laptop", label: "代码", color: "#4c83da", keywords: "code computer 电脑 编程" },
  { id: "kubai:terminal", label: "终端", color: "#627393", keywords: "shell command 命令行" },
  { id: "kubai:hammer", label: "工具", color: "#c57b47", keywords: "tools" },
  { id: "kubai:wrench", label: "维修", color: "#5587b7", keywords: "repair" },
  { id: "kubai:paintbrush", label: "画笔", color: "#995bde", keywords: "art 绘画" },
  { id: "kubai:palette", label: "调色", color: "#ed6690", keywords: "design art 设计" },
  { id: "kubai:camera", label: "相机", color: "#637799", keywords: "photo 摄影" },
  { id: "kubai:clapperboard", label: "影片", color: "#6f66b1", keywords: "film movie video 电影 视频" },
  { id: "kubai:music", label: "音乐", color: "#d95292", keywords: "song 歌曲" },
  { id: "kubai:gamepad", label: "游戏", color: "#8661d6", keywords: "gaming" },
  { id: "kubai:running-shoe", label: "运动", color: "#24a88e", keywords: "sport sports fitness 跑步" },
  { id: "kubai:plane", label: "飞机", color: "#358be3", keywords: "travel flight 旅行" },
  { id: "kubai:car", label: "汽车", color: "#e6504e", keywords: "drive" },
  { id: "kubai:map", label: "地图", color: "#49ab81", keywords: "travel 旅行" },
  { id: "kubai:globe", label: "地球", color: "#218bc4", keywords: "earth world internet 世界" },
  { id: "kubai:cloud", label: "云", color: "#5f9ee2", keywords: "weather 天气" },
  { id: "kubai:shopping-cart", label: "购物", color: "#3593d8", keywords: "shop" },
  { id: "kubai:shopping-bag", label: "袋子", color: "#e76698", keywords: "shop" },
  { id: "kubai:credit-card", label: "银行卡", color: "#7167d8", keywords: "money 支付" },
  { id: "kubai:chart-bar", label: "图表", color: "#279e82", keywords: "data 数据" },
  { id: "kubai:mail", label: "邮件", color: "#358be3", keywords: "email" },
  { id: "kubai:message-circle", label: "聊天", color: "#34ae77", keywords: "chat 聊天" },
  { id: "kubai:users", label: "朋友", color: "#5878d5", keywords: "friends people 社交" },
  { id: "kubai:calendar", label: "日历", color: "#e45760", keywords: "date schedule 日程" },
  { id: "kubai:circle-check", label: "完成", color: "#32ab76", keywords: "done todo 完成" },
  { id: "kubai:brain", label: "思考", color: "#e171a2", keywords: "thinking" },
  { id: "kubai:coffee", label: "咖啡", color: "#b3724e", keywords: "cafe" },
  { id: "kubai:utensils", label: "餐饮", color: "#df8140", keywords: "food dining 美食" },
  { id: "kubai:paw", label: "宠物", color: "#c38a57", keywords: "pets" },
  { id: "kubai:flag", label: "旗帜", color: "#ed5359", keywords: "goal 目标" },
  { id: "kubai:lock", label: "锁定", color: "#d19a38", keywords: "private secure 隐私" },
] as const;

export type SpaceIconId = typeof SPACE_ICONS[number]["id"];
const presetIds = new Set<string>(SPACE_ICONS.map(item => item.id));

export function isSpacePreset(value: string): value is SpaceIconId {
  return presetIds.has(value);
}

export function searchSpaceIcons(text: string, translate: (label: string) => string) {
  const query = normalized(text);
  if (!query) return [];
  return SPACE_ICONS.filter(({ id, label, keywords }) =>
    normalized([id.slice("kubai:".length), label, translate(label), keywords].join(" ")).includes(query),
  );
}

/** Everyday words whose Unicode names don't say them. From Zigzag's EmojiSearch. */
const KEYWORDS: Record<string, string[]> = {
  "😀": ["happy", "smile"],
  "😃": ["happy", "smile"],
  "😄": ["happy", "smile"],
  "😊": ["happy", "smile", "blush"],
  "🙂": ["smile"],
  "😂": ["lol", "laugh", "funny"],
  "🤣": ["lol", "laugh", "rofl"],
  "😍": ["love", "crush"],
  "🥰": ["love"],
  "😘": ["kiss", "love"],
  "😢": ["sad", "tear"],
  "😭": ["sad", "sob"],
  "😡": ["angry", "mad"],
  "😠": ["angry", "mad"],
  "🤔": ["think", "hmm"],
  "😎": ["cool"],
  "😴": ["sleep", "tired"],
  "🤯": ["mind blown"],
  "❤️": ["love", "red heart"],
  "💕": ["love"],
  "💖": ["love"],
  "👍": ["yes", "like", "ok", "good"],
  "👎": ["no", "dislike", "bad"],
  "👌": ["ok", "okay", "perfect"],
  "👋": ["hi", "hello", "bye", "wave"],
  "🙏": ["please", "thanks", "pray"],
  "👏": ["applause", "bravo"],
  "💪": ["strong", "gym", "muscle"],
  "🔥": ["hot", "lit", "fire"],
  "✨": ["magic", "shiny"],
  "🎉": ["party", "celebrate"],
  "🎊": ["party", "celebrate"],
  "💯": ["hundred", "perfect"],
  "✅": ["done", "check", "yes"],
  "❌": ["no", "wrong"],
  "⭐": ["favorite"],
  "💰": ["money", "cash"],
  "💵": ["money", "cash", "dollar"],
  "💸": ["money", "spend"],
  "📈": ["growth", "stocks"],
  "💼": ["work", "job", "office"],
  "🏠": ["home"],
  "🏡": ["home"],
  "📚": ["study", "read", "school"],
  "🎓": ["school", "study", "university"],
  "💻": ["computer", "code", "work"],
  "⌨️": ["code", "type"],
  "🐛": ["bug"],
  "🚀": ["launch", "ship", "fast"],
  "🎮": ["game", "gaming"],
  "🎵": ["music", "song"],
  "🎶": ["music", "song"],
  "🍕": ["food"],
  "🍔": ["food", "burger"],
  "☕": ["coffee", "cafe"],
  "✈️": ["travel", "flight", "plane"],
  "🌍": ["world", "globe", "earth", "travel"],
  "🛒": ["shopping", "cart"],
  "📝": ["note", "write", "todo"],
  "📅": ["calendar", "date", "schedule"],
  "🔒": ["lock", "private", "secure"],
  "💡": ["idea"],
  "⚽": ["football", "sport"],
  "🏃": ["run", "sport"],
  "🐶": ["dog", "puppy"],
  "🐱": ["cat", "kitty"],
  "🌸": ["flower", "spring"],
  "🌙": ["night", "moon"],
  "☀️": ["sun", "weather"],
  "🎂": ["birthday", "cake"],
};

let index: EmojiEntry[] | undefined;

const segmenter = new Intl.Segmenter(undefined, { granularity: "grapheme" });

/** Lowercased, trimmed, one space between words. Hyphens count as spaces. */
export function normalized(text: string): string {
  return text
    .toLowerCase()
    .split(/[ \-\n\r]+/)
    .filter(Boolean)
    .join(" ");
}

function rank(entry: EmojiEntry, query: string, words: string[]): number | undefined {
  if (entry.name === query) return 0;
  if (entry.name.startsWith(query)) return 1;
  if (words.every((word) => entry.words.some((part) => part.startsWith(word)))) return 2;
  if (query.length >= 4 && entry.name.includes(query)) return 3;
  if (entry.keywords.some((word) => word === query || word.startsWith(query))) return 4;
  return undefined;
}

/** Matches, best first. Shorter names win ties, then Unicode order. */
export function searchEmoji(text: string, entries?: EmojiEntry[]): EmojiEntry[] {
  const query = normalized(text);
  if (!query) return [];
  const words = query.split(" ");
  return (entries ?? emojiIndex())
    .map((entry, offset) => {
      const score = rank(entry, query, words);
      return score === undefined ? undefined : { score, offset, entry };
    })
    .filter((item): item is { score: number; offset: number; entry: EmojiEntry } => item !== undefined)
    .sort((a, b) => a.score - b.score || a.entry.name.length - b.entry.name.length || a.offset - b.offset)
    .map((item) => item.entry);
}

export function emojiIndex(): EmojiEntry[] {
  return index ??= (rawEmoji as [string, string][]).map(([emoji, name]) => ({
    emoji,
    name,
    words: name.split(/[\s-]+/).filter(Boolean),
    keywords: KEYWORDS[emoji] ?? [],
  }));
}

function isEmojiPresentation(char: string): boolean {
  return /^\p{Emoji_Presentation}$/u.test(char);
}
function isEmojiScalar(char: string): boolean {
  return /^\p{Emoji}$/u.test(char);
}

/** The last emoji grapheme: a presentation emoji, or one asked to show (VS16 or a keycap). */
export function lastEmoji(text: string): string | undefined {
  const parts = [...segmenter.segment(text)].map((part) => part.segment);
  for (let index = parts.length - 1; index >= 0; index -= 1) {
    const cluster = parts[index]!;
    const chars = [...cluster];
    if (chars.some(isEmojiPresentation)) return cluster;
    if (chars.some(isEmojiScalar) && chars.some((char) => char === "\uFE0F" || char === "\u20E3")) return cluster;
  }
  return undefined;
}

/** Nothing, an emoji to use as the icon, or a name to search. */
export function fieldState(text: string, shown?: string): FieldState {
  if (!text) return { type: "empty" };
  const typed = shown ? text.replaceAll(shown, "") : text;
  const emoji = lastEmoji(typed);
  if (emoji) return { type: "emoji", emoji };
  if (!typed && shown) return { type: "emoji", emoji: shown };
  return { type: "search", text: typed };
}

/** Clicking the chosen icon again clears it. */
export function toggled(icon: string, selected?: string): string | undefined {
  return icon === selected ? undefined : icon;
}

/** Deleting the emoji in the field clears the icon. */
export function clearsEmoji(text: string, selected?: string): boolean {
  return text === "" && cleanEmoji(selected) !== undefined;
}

export function cleanIcon(value: unknown): string | undefined {
  if (typeof value === "string" && isSpacePreset(value.trim())) return value.trim();
  return cleanEmoji(value);
}

/** Only emoji belong in the text field. Never show a preset ID as a query. */
export function cleanEmoji(value: unknown): string | undefined {
  if (typeof value !== "string") return undefined;
  const text = value.trim();
  if (!text || [...text].length > 48) return undefined;
  if ([...text].some((char) => {
    const code = char.codePointAt(0)!;
    return code < 32 || code === 127;
  })) return undefined;
  if (lastEmoji(text) === text) return text;
  return undefined;
}
