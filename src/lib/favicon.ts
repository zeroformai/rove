export function sameOrigin(a: string, b: string): boolean {
  try { return new URL(a).origin === new URL(b).origin; } catch { return false; }
}

/** Sample the decoded icon once, without requesting another copy of it. */
export function faviconPalette(image: HTMLImageElement): string[] {
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = 16;
  const context = canvas.getContext("2d");
  if (!context) return [];
  let pixels: Uint8ClampedArray;
  try {
    context.drawImage(image, 0, 0, 16, 16);
    pixels = context.getImageData(0, 0, 16, 16).data;
  } catch {
    // A remote icon can be displayed even when its pixels cannot be read.
    return [];
  }

  // Group similar shades, favouring brand colours over neutral backgrounds.
  const buckets = new Map<number, { r: number; g: number; b: number; weight: number }>();
  for (let i = 0; i < pixels.length; i += 4) {
    const r = pixels[i], g = pixels[i + 1], b = pixels[i + 2], alpha = pixels[i + 3];
    if (alpha < 64) continue;
    const key = (r >> 5) * 64 + (g >> 5) * 8 + (b >> 5);
    const bucket = buckets.get(key) ?? { r, g, b, weight: 0 };
    bucket.weight += alpha * (32 + Math.max(r, g, b) - Math.min(r, g, b));
    buckets.set(key, bucket);
  }
  const sorted = [...buckets.values()].sort((a, b) => b.weight - a.weight);
  const first = sorted[0];
  if (!first) return [];
  const second = sorted.find(c => c.weight >= first.weight * .12 &&
    Math.hypot(c.r - first.r, c.g - first.g, c.b - first.b) > 70);
  return (second ? [first, second] : [first]).map(c => `rgb(${c.r} ${c.g} ${c.b})`);
}
