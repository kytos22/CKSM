const blue = "#72bdff";
const track = "#223149";
const icon = "#a9c5e1";

function escapeText(value) {
  return value.replace(/[&<>]/g, (char) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[char]);
}

function fill(level, x, y, width, height, color) {
  if (level === 0) return "";
  const filled = Number((width * level).toFixed(2));
  return `<rect id="level-fill" x="${x}" y="${y}" width="${filled}" height="${height}" rx="${Math.min(filled / 2, 4)}" fill="${color}"/>`;
}

function battery(level, color, charging) {
  return `
    <rect x="23" y="45" width="92" height="45" rx="9" stroke="${icon}" stroke-width="3" fill="none"/>
    <path d="M119 60h3a3 3 0 0 1 3 3v9a3 3 0 0 1-3 3h-3z" fill="${icon}"/>
    <rect x="31" y="53" width="76" height="29" rx="4" fill="${track}"/>
    ${fill(level, 31, 53, 76, 29, color)}
    ${charging ? `<path id="charge-bolt" d="M113 15l-7 11h6l-2 8 9-12h-7l2-7z" fill="${color}"/>` : ""}`;
}

function gauge(metric, level) {
  const symbol = metric === "brightness"
    ? `<circle cx="72" cy="51" r="7"/><path d="M72 38v3m0 20v3m-13-13h3m20 0h3m-22-9 2 2m14 14 2 2m-18 0 2-2m14-14 2-2"/>`
    : `<path d="M59 47h6l8-6v20l-8-6h-6z"/><path d="M78 47a6 6 0 0 1 0 8m5-12a11 11 0 0 1 0 16"/>`;
  return `
    <g fill="none" stroke="${icon}" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round">${symbol}</g>
    <rect x="25" y="77" width="94" height="9" rx="4" fill="${track}"/>
    ${fill(level, 25, 77, 94, 9, blue)}`;
}

export function levelImage({ metric, level, caption, value, charging }) {
  let color = blue;
  if (metric === "battery") {
    if (charging) color = "#6be3a9";
    else if (level <= 0.1) color = "#ff797d";
    else if (level <= 0.2) color = "#ffc069";
  }
  const graphic = metric === "battery" ? battery(level, color, charging) : gauge(metric, level);
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="144" height="144" viewBox="0 0 144 144">
    <rect width="144" height="144" fill="#0b1321"/>
    <rect x="5" y="5" width="134" height="134" rx="17" stroke="#293b55" stroke-width="2" fill="none"/>
    <g font-family="Arial, sans-serif" text-anchor="middle" font-weight="700">
      <text x="72" y="29" font-size="16" letter-spacing="1" fill="#b9cde3">${escapeText(caption)}</text>
      <text x="72" y="124" font-size="34" fill="#f3f7ff">${escapeText(value)}</text>
    </g>
    ${graphic}
  </svg>`;
  return `data:image/svg+xml,${encodeURIComponent(svg)}`;
}
