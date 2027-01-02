// The things the drawing tools make (D121, D142), in the image's own pixels:
// how each is painted, found again by the pointer, and moved.

export const FONT = 'system-ui, sans-serif';
export const LINE_HEIGHT = 1.35;
const MARKER_ALPHA = 0.4;
/** Half the angle at the tip of an arrow's head. */
const HEAD_SPREAD = Math.PI / 7;

export const font = (size) => `600 ${size}px ${FONT}`;

/** The rectangle between two corners, in whole pixels inside the image. It is
 * rounded outwards, so a hidden area is never smaller than what was dragged. */
export function between(a, b, width, height) {
  const clamp = (n, hi) => Math.max(0, Math.min(hi, n));
  const x = clamp(Math.floor(Math.min(a.x, b.x)), width);
  const y = clamp(Math.floor(Math.min(a.y, b.y)), height);
  return {
    x, y,
    width: clamp(Math.ceil(Math.max(a.x, b.x)), width) - x,
    height: clamp(Math.ceil(Math.max(a.y, b.y)), height) - y,
  };
}

/** Smoothed through the middle of each step. */
function line(ctx, [first, ...rest]) {
  ctx.beginPath();
  ctx.moveTo(first.x, first.y);
  if (!rest.length) ctx.lineTo(first.x + 0.01, first.y);
  rest.forEach((p, i) => {
    const next = rest[i + 1];
    if (next) ctx.quadraticCurveTo(p.x, p.y, (p.x + next.x) / 2, (p.y + next.y) / 2);
    else ctx.lineTo(p.x, p.y);
  });
  ctx.stroke();
}

function arrow(ctx, { points: [from, to], width }) {
  const length = Math.hypot(to.x - from.x, to.y - from.y);
  const head = Math.min(length, width * 4);
  const angle = Math.atan2(to.y - from.y, to.x - from.x);
  const at = (distance, turn) => ({ x: to.x - distance * Math.cos(angle + turn), y: to.y - distance * Math.sin(angle + turn) });
  // The line stops inside the head, so that the tip stays sharp.
  line(ctx, [from, at(head * 0.8, 0)]);
  const [left, right] = [at(head, HEAD_SPREAD), at(head, -HEAD_SPREAD)];
  ctx.beginPath();
  ctx.moveTo(to.x, to.y);
  ctx.lineTo(left.x, left.y);
  ctx.lineTo(right.x, right.y);
  ctx.closePath();
  ctx.fill();
}

/** WebKit shapes the text, so Hindi and other scripts come out as typed. */
function text(ctx, s) {
  ctx.font = font(s.size);
  ctx.textBaseline = 'middle';
  s.text.split('\n').forEach((row, i) => ctx.fillText(row, s.x, s.y + (i + 0.5) * s.size * LINE_HEIGHT));
}

/** The width and height that `s.text` takes up. */
export function measure(ctx, s) {
  ctx.save();
  ctx.font = font(s.size);
  const rows = s.text.split('\n');
  const width = Math.ceil(Math.max(...rows.map((row) => ctx.measureText(row).width)));
  ctx.restore();
  return { width, height: Math.ceil(rows.length * s.size * LINE_HEIGHT) };
}

export function paint(ctx, s) {
  ctx.save();
  ctx.globalAlpha = s.tool === 'marker' ? MARKER_ALPHA : 1;
  ctx.strokeStyle = ctx.fillStyle = s.color;
  ctx.lineWidth = s.width;
  ctx.lineCap = 'round';
  ctx.lineJoin = 'round';
  if (s.tool === 'hide') ctx.fillRect(s.x, s.y, s.width, s.height);
  else if (s.tool === 'rect') {
    ctx.lineWidth = s.line;
    ctx.strokeRect(s.x, s.y, s.width, s.height);
  } else if (s.tool === 'text') text(ctx, s);
  else if (s.tool === 'arrow') arrow(ctx, s);
  else line(ctx, s.points);
  ctx.restore();
}

/** The distance from `p` to the line from `a` to `b`. */
function distance(p, a, b) {
  const [dx, dy] = [b.x - a.x, b.y - a.y];
  const length = dx * dx + dy * dy;
  const t = length ? Math.max(0, Math.min(1, ((p.x - a.x) * dx + (p.y - a.y) * dy) / length)) : 0;
  return Math.hypot(p.x - a.x - t * dx, p.y - a.y - t * dy);
}

const inside = (r, p, slack) => p.x >= r.x - slack && p.x <= r.x + r.width + slack
  && p.y >= r.y - slack && p.y <= r.y + r.height + slack;

/** Whether `p` is on `s`, give or take `slack` pixels. */
export function touches(s, p, slack) {
  if (s.tool === 'hide' || s.tool === 'text') return inside(s, p, slack);
  if (s.tool === 'rect') {
    const reach = s.line / 2 + slack;
    return inside(s, p, reach)
      && !(p.x > s.x + reach && p.x < s.x + s.width - reach && p.y > s.y + reach && p.y < s.y + s.height - reach);
  }
  return s.points.some((q, i) => distance(p, s.points[Math.max(0, i - 1)], q) <= s.width / 2 + slack);
}
