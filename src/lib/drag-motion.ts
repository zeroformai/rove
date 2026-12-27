export const dragThreshold = 5;

// Sample once per paint so high-frequency pointer events don't amplify the tilt.
export function createDragTilt(press: { x: number; y: number }) {
  let previousX = press.x, previousY = press.y, previousTime = 0;
  let speed = 0, angle = 0, angularSpeed = 0;
  return (x: number, y: number, now: number) => {
    const dt = previousTime ? Math.max(1, Math.min(48, now - previousTime)) : 16;
    // Horizontal travel leads the rotation. Vertical reordering gives a softer swing.
    const travel = x - previousX - (y - previousY) * 0.55;
    previousX = x;
    previousY = y;
    previousTime = now;
    const change = (travel / dt - speed) * (1 - Math.exp(-dt / 42));
    speed += change;
    const acceleration = change / dt;
    const target = 6 * Math.tanh(speed * 0.62 + acceleration * 35);
    // Integrate the damped spring in small steps even when a frame is late.
    const steps = Math.ceil(dt / 8);
    const seconds = dt / steps / 1000;
    for (let i = 0; i < steps; i++) {
      angularSpeed += ((target - angle) * 1100 - angularSpeed * 49) * seconds;
      angle += angularSpeed * seconds;
    }
    if (Math.abs(speed) < 0.002 && Math.abs(angle) < 0.015 && Math.abs(angularSpeed) < 0.3) {
      speed = angle = angularSpeed = previousTime = 0;
    }
    return { angle, moving: previousTime !== 0 };
  };
}

// Both drag surfaces use the same release curve. The preview rotates back
// around the pointer's grip as it travels to its final layout position.
export function dropMotion(preview: HTMLElement, fromX: number, fromY: number, dx: number, dy: number) {
  const angle = Math.asin(new DOMMatrix(preview.style.transform || undefined).b);
  const start = performance.now();
  return (now: number) => {
    const t = Math.max(0, (now - start) / 180);
    if (t >= 1) return false;
    const remaining = (1 - t) ** 3;
    const tx = dx + (fromX - dx) * remaining;
    const ty = dy + (fromY - dy) * remaining;
    preview.style.transform = `translate3d(${tx}px, ${ty}px, 0) rotate(${angle * remaining}rad)`;
    return true;
  };
}
