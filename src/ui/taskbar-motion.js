"use strict";

// The exact solution of a critically damped spring lets the button reverse
// direction mid-flight, including on displays with variable refresh rates.
function createTaskbarMotion({ root, shape, trigger, amount, number, mark, panel, providers, arrow, suffix, setRegion }) {
  const reduced = matchMedia("(prefers-reduced-motion: reduce)");
  const menu = { position: 0, velocity: 0, goal: 0 };
  const rail = { position: 0, velocity: 0, goal: 0 };
  let frame = 0, last = 0, regionKey = "";
  let width, height, left, right, top, bottom, center, textWidth, scale, offset;

  function region(expanded) {
    const regions = expanded
      ? [[2 + (rail.goal || rail.position ? 0 : offset), 3, width, 382], [left - 6, 382, width, height]]
      : [[left, top, right, bottom]];
    const pixels = regions.map((rect) => rect.map((v) => Math.round(v * devicePixelRatio)));
    const key = JSON.stringify(pixels);
    if (regionKey !== key) {
      regionKey = key;
      setRegion(pixels).catch(() => { regionKey = ""; });
    }
  }

  function reveal(value, start) {
    const x = Math.max(0, (value - start) / (1 - start));
    return x * x * (3 - 2 * x);
  }

  function move(node, x, y, size) {
    node.style.transform = `translate3d(${x}px,${y}px,0) scale(${size})`;
  }

  let lastMenu, lastRail;
  function paint(force = false) {
    const p = menu.position;
    const mix = (a, b) => a + (b - a) * p;
    const x = mix(left, 7 + offset * (1 - rail.position));
    const y = mix(top, 8);
    const waist = mix(center, 377);
    const base = (bottom - top) / 2;
    const r = mix(base, 24);
    const inner = 15 * p;
    const outer = 23 * p;
    // The right edge and the bottom of the original button never move.
    shape.setAttribute("d", [
      `M${right} ${bottom - base} Q${right} ${bottom} ${right - base} ${bottom}`,
      `H${left + base} Q${left} ${bottom} ${left} ${bottom - base}`,
      `V${waist + inner} Q${left} ${waist} ${left - inner} ${waist}`,
      `H${x + outer} Q${x} ${waist} ${x} ${waist - outer}`,
      `V${y + r} Q${x} ${y} ${x + r} ${y}`,
      `H${right - r} Q${right} ${y} ${right} ${y + r} Z`,
    ].join(" "));
    // Only touch the moving layers. Inherited custom properties here would
    // invalidate all the labels, gauges and controls on every frame.
    if (force || lastRail !== rail.position) {
      lastRail = rail.position;
      providers.style.opacity = reveal(lastRail, .42);
      providers.style.transform = `translate3d(${(1 - lastRail) * 45}px,0,0)`;
    }
    if (!force && lastMenu === p) return;
    lastMenu = p;
    const start = (left + right - (textWidth + 55) * scale) / 2;
    const markScale = scale * 2;
    // Move the original glyphs into the heading. Nothing cross-fades in
    // their place and the percentage is only rendered once.
    move(mark, mix(start, offset + 30), mix(center - 10 * markScale, 26), mix(markScale, 1));
    move(number, mix(start + 55 * scale, offset + 28) + 54 * p * (1 - p),
      mix(center - 24 * scale, 56), mix(scale, 1));
    panel.style.opacity = reveal(p, .66);
    panel.style.transform = `translate3d(0,${(1 - p) * 168}px,0)`;
    arrow.style.opacity = reveal(p, .74);
    suffix.style.opacity = reveal(p, .82);
  }

  function advance(axis, elapsed, speed) {
    if (axis.position === axis.goal && !axis.velocity) return false;
    const distance = axis.position - axis.goal;
    const impulse = axis.velocity + speed * distance;
    const decay = Math.exp(-speed * elapsed);
    axis.position = axis.goal + (distance + impulse * elapsed) * decay;
    axis.velocity = (axis.velocity - speed * impulse * elapsed) * decay;
    if (reduced.matches || (Math.abs(axis.position - axis.goal) < .0008 && Math.abs(axis.velocity) < .02)) {
      axis.position = axis.goal;
      axis.velocity = 0;
      return false;
    }
    return true;
  }

  function animate(time) {
    const elapsed = Math.max(0, time - last) / 1000;
    last = time;
    const moving = advance(menu, elapsed, menu.goal ? 36 : 41);
    const widening = advance(rail, elapsed, 37);
    frame = moving || widening ? requestAnimationFrame(animate) : 0;
    if (!frame) region(Boolean(menu.goal));
    paint();
  }

  function start() {
    if (menu.goal) region(true);
    if (frame) return;
    last = performance.now();
    if (reduced.matches) animate(last);
    else frame = requestAnimationFrame(animate);
  }

  function layout() {
    width = innerWidth;
    height = innerHeight;
    offset = Math.max(0, width - 352);
    root.style.setProperty("--offset", offset + "px");
    // Rust reserves 394 logical px above the unscaled 116 physical px slot.
    const pixel = 1 / devicePixelRatio;
    const gap = 6 * pixel;
    left = width - 110 * pixel;
    right = width - gap;
    top = Math.min(394, height - 16 * pixel) + 2 * pixel;
    bottom = height - 2 * pixel;
    center = (top + bottom) / 2;
    textWidth = amount.offsetWidth;
    scale = Math.min(21 * pixel / 46, (bottom - top) / 54, (right - left - 12 * pixel) / (textWidth + 55));
    root.style.setProperty("--gap", gap + "px");
    trigger.style.left = left + "px";
    trigger.style.width = (right - left) + "px";
    trigger.style.height = (height - top) + "px";
    region(Boolean(menu.position || menu.goal));
    paint(true);
  }

  window.addEventListener("resize", layout);
  layout();
  return {
    layout,
    expand(open) {
      menu.goal = Number(open);
      start();
    },
    showProviders(visible) {
      if (rail.goal === Number(visible)) return;
      rail.goal = Number(visible);
      if (menu.goal || menu.position) start();
      else {
        rail.position = rail.goal;
        rail.velocity = 0;
        paint();
      }
    },
  };
}
