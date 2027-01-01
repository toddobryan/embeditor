// The part of the editor that must run in the page: input and measuring.
// `lib.rs` runs this with `eval`, inside an async function where `dioxus` is
// the channel to Rust. The elements are described in `view.rs`.
//
// Positions are {path, line, col}: `path` is a document's data-path, and
// `col` counts chars (code points), with an embed as one.

const id = await dioxus.recv();
let scroll;
while (!(scroll = document.getElementById(id))) {
  await new Promise(requestAnimationFrame);
}
const content = scroll.querySelector(":scope > .em-content");
const root = content.querySelector(":scope > .em-doc");
const overlay = content.querySelector(":scope > .em-overlay");
const input = content.querySelector(":scope > .em-input");
const shades = overlay.appendChild(document.createElement("div"));
const selection = overlay.appendChild(document.createElement("div"));
const caret = overlay.appendChild(document.createElement("div"));
caret.className = "em-caret";

// ---- sending commands ----

// Rust handles commands in order, but we go on receiving input before the
// page shows their effects. Jobs that measure the page wait until it's up to
// date, and later jobs wait behind them.
let seq = 0;
const jobs = [];
// While Rust prepares a copy, everything waits, so that a cut deletes what was
// copied and nothing typed since.
let copying = null;

const send = (type, args) => dioxus.send({ seq: ++seq, command: { type, ...args } });

function pump() {
  while (jobs.length && !copying && (!jobs[0].measures || Number(content.dataset.ack) >= seq)) {
    jobs.shift().run();
  }
}

function enqueue(job) {
  // Only the latest mouse position matters.
  if (job.drag && jobs.at(-1)?.drag) jobs.pop();
  jobs.push(job);
  pump();
}

const command = (type, args) =>
  enqueue({
    run() {
      goalX = null;
      send(type, args);
    },
  });

// ---- measuring ----

const graphemes = new Intl.Segmenter(undefined, { granularity: "grapheme" });
const charCount = (s) => {
  let n = 0;
  for (const _ of s) n++;
  return n;
};

const docAt = (path) => content.querySelector(`.em-doc[data-path="${path}"]`);

// The parts of a line: runs of text, and embeds.
const segments = (line) =>
  Array.from(line.children, (el) => {
    const embed = el.dataset.embed !== undefined;
    const text = embed ? "" : el.textContent;
    return { el, embed, text, len: embed ? 1 : charCount(text) };
  });

// Client rect of a UTF-16 range of a run of text.
function textRect(segment, start, end) {
  const range = document.createRange();
  range.setStart(segment.el.firstChild, start);
  range.setEnd(segment.el.firstChild, end);
  return range.getBoundingClientRect();
}

// Client {x, top, height} of the caret at a column.
function caretInLine(line, col) {
  const edge = (r, right) => ({ x: right ? r.right : r.left, top: r.top, height: r.height });
  let found = null;
  let start = 0;
  for (const s of segments(line)) {
    // Prefer text to embeds where they meet, for a normal-height caret.
    if (start <= col && col <= start + s.len && (!found || !s.embed)) {
      const k = col - start;
      if (s.embed) {
        found = edge(s.el.getBoundingClientRect(), k === 1);
      } else {
        const units = (n) => Array.from(s.text).slice(0, n).join("").length;
        found =
          k < s.len
            ? edge(textRect(s, units(k), units(k + 1)), false)
            : edge(textRect(s, units(k - 1), units(k)), true);
      }
    }
    start += s.len;
  }
  return found ?? edge(line.getBoundingClientRect(), false);
}

// The column in a line nearest to a client x coordinate.
function columnAt(line, x) {
  let col = 0;
  for (const s of segments(line)) {
    const r = s.el.getBoundingClientRect();
    if (x >= r.right) {
      col += s.len;
      continue;
    }
    if (s.embed) return col + (x > (r.left + r.right) / 2 ? 1 : 0);
    for (const { segment, index } of graphemes.segment(s.text)) {
      const g = textRect(s, index, index + segment.length);
      if (x < (g.left + g.right) / 2) return col;
      col += charCount(segment);
    }
    return col;
  }
  return col;
}

// The position nearest to a point in client coordinates.
function hit(x, y) {
  const el = document.elementFromPoint(x, y);
  const doc = (root.contains(el) && el.closest(".em-doc")) || root;
  const lines = Array.from(doc.children);
  // The first line that ends below the point.
  let [lo, hi] = [0, lines.length - 1];
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (lines[mid].getBoundingClientRect().bottom <= y) lo = mid + 1;
    else hi = mid;
  }
  return { path: doc.dataset.path, line: lo, col: columnAt(lines[lo], x) };
}

// One line up or down, aiming for client coordinate `x`. Goes into boxes
// that lie there and out of boxes at their edges; when extending a selection,
// boxes are passed over whole.
function vertical(pos, x, down, extend) {
  let doc = docAt(pos.path);
  let line = pos.line;
  for (;;) {
    const next = doc.children[line + (down ? 1 : -1)];
    if (next) return land(next, x, down, extend);
    const box = doc.closest(".em-box");
    if (!box || !root.contains(box)) {
      const el = doc.children[line];
      const col = segments(el).reduce((n, s) => n + s.len, 0);
      return { path: doc.dataset.path, line, col: down ? col : 0 };
    }
    const outer = box.closest(".em-line");
    doc = outer.parentElement;
    line = Array.prototype.indexOf.call(doc.children, outer);
  }
}

function land(line, x, down, extend) {
  if (!extend) {
    for (const s of segments(line)) {
      const r = s.el.getBoundingClientRect();
      const inner = s.embed && s.el.querySelector(":scope > .em-doc");
      if (inner && r.left <= x && x <= r.right) {
        return land(down ? inner.firstElementChild : inner.lastElementChild, x, down, extend);
      }
    }
  }
  const doc = line.parentElement;
  return {
    path: doc.dataset.path,
    line: Array.prototype.indexOf.call(doc.children, line),
    col: columnAt(line, x),
  };
}

// ---- drawing ----

function shownSelection() {
  const { path, anchor, head } = content.dataset;
  const parse = (s) => {
    const [line, col] = s.split(":").map(Number);
    return { path, line, col };
  };
  return { anchor: parse(anchor), head: parse(head) };
}

function draw() {
  const { anchor, head } = shownSelection();
  const doc = docAt(head.path);
  const line = doc?.children[head.line];
  if (!line) return; // between updates; there will be another
  const origin = content.getBoundingClientRect();

  const rects = [];
  const backward = head.line < anchor.line || (head.line === anchor.line && head.col < anchor.col);
  const [from, to] = backward ? [head, anchor] : [anchor, head];
  if (from.line !== to.line || from.col !== to.col) {
    for (let n = from.line; n <= to.line && doc.children[n]; n++) {
      const el = doc.children[n];
      const box = el.getBoundingClientRect();
      const left = caretInLine(el, n === from.line ? from.col : 0).x;
      const end = segments(el).reduce((sum, s) => sum + s.len, 0);
      // The extra width shows that the line break is included.
      const right = n === to.line ? caretInLine(el, to.col).x : caretInLine(el, end).x + 6;
      if (right > left) rects.push([left, box.top, right - left, box.height]);
    }
  }
  const at = caretInLine(line, head.col);

  shades.replaceChildren(
    ...shadeRects(doc).map(({ color, rect: [x, y, w, h] }) => {
      const el = document.createElement("div");
      el.className = "em-shade";
      el.dataset.color = color;
      place(el, x - origin.left, y - origin.top, w, h);
      return el;
    }),
  );
  selection.replaceChildren(
    ...rects.map(([x, y, w, h]) => {
      const el = document.createElement("div");
      el.className = "em-selection";
      place(el, x - origin.left, y - origin.top, w, h);
      return el;
    }),
  );
  const [x, y] = [at.x - origin.left, at.top - origin.top];
  place(caret, x, y, 2, at.height);
  input.style.left = `${x}px`;
  input.style.top = `${y}px`;
  input.style.height = `${at.height}px`;
  caret.classList.toggle("em-blink");
  return { x, y, w: 2, h: at.height };
}

// Client rects of the parts to shade, outer ones first, so that inner ones
// cover them. As in DrRacket, a part of several lines goes to the right edge,
// and starts again at the left edge.
function shadeRects(doc) {
  const rects = [];
  const { left, right } = doc.getBoundingClientRect();
  for (const shade of doc.dataset.shades?.split(" ").filter(Boolean) ?? []) {
    const [color, ...ends] = shade.split(":");
    const [fromLine, fromCol, toLine, toCol] = ends.map(Number);
    const [first, last] = [doc.children[fromLine], doc.children[toLine]];
    if (!first || !last) continue;
    const add = (x0, y0, x1, y1) => {
      if (x1 > x0 && y1 > y0) rects.push({ color, rect: [x0, y0, x1 - x0, y1 - y0] });
    };
    const top = first.getBoundingClientRect();
    const bottom = last.getBoundingClientRect();
    const start = caretInLine(first, fromCol).x;
    const end = caretInLine(last, toCol).x;
    if (first === last) {
      add(start, top.top, end, top.bottom);
    } else {
      add(start, top.top, right, top.bottom);
      add(left, top.bottom, right, bottom.top);
      add(left, bottom.top, end, bottom.bottom);
    }
  }
  return rects;
}

function place(el, x, y, w, h) {
  Object.assign(el.style, {
    left: `${x}px`,
    top: `${y}px`,
    width: `${w}px`,
    height: `${h}px`,
  });
}

// Scroll as little as possible to show a rectangle, with a margin around it.
function reveal(r) {
  const margin = 16;
  const nudge = (pos, size, start, len) => {
    const [lo, hi] = [start - margin, start + len + margin];
    if (lo < pos || len + 2 * margin > size) return Math.max(lo, 0);
    return hi > pos + size ? hi - size : pos;
  };
  scroll.scrollTop = nudge(scroll.scrollTop, scroll.clientHeight, r.y, r.h);
  scroll.scrollLeft = nudge(scroll.scrollLeft, scroll.clientWidth, r.x, r.w);
}

function update() {
  showImages();
  const r = draw();
  if (r) reveal(r);
  pump();
}

// Object URLs by data-image.
const images = new Map();

function showImages() {
  for (const img of root.querySelectorAll("img[data-image]:not([src])")) {
    const url = images.get(Number(img.dataset.image));
    if (!url) continue;
    img.decoding = "sync"; // so that redrawing a line doesn't make it flicker
    img.src = url;
  }
}

// This runs after a whole update to the page but before it's painted.
const changes = new MutationObserver(update);
changes.observe(content, {
  attributes: true,
  attributeFilter: ["data-path", "data-anchor", "data-head", "data-ack"],
});
changes.observe(root, { childList: true, characterData: true, subtree: true });
// Fonts can load late, or change size.
const resizes = new ResizeObserver(draw);
resizes.observe(root);
document.fonts.addEventListener("loadingdone", draw);
update();

// ---- input ----

let composing = false;
// Horizontal target, relative to `content`, for consecutive up/down moves.
let goalX = null;
// Escape at the root lets the next Tab leave the editor.
let releaseTab = false;

function moveVertically(down, lines, extend) {
  enqueue({
    measures: true,
    run() {
      let pos = shownSelection().head;
      const line = docAt(pos.path)?.children[pos.line];
      if (!line) return;
      const left = content.getBoundingClientRect().left;
      goalX ??= caretInLine(line, pos.col).x - left;
      for (let i = 0; i < lines; i++) pos = vertical(pos, goalX + left, down, extend);
      send("moveTo", { pos, extend });
    },
  });
}

function exitBox() {
  enqueue({
    measures: true,
    run() {
      goalX = null;
      if (content.dataset.path === root.dataset.path) releaseTab = true;
      else send("exitBox");
    },
  });
}

// Returns whether the key was ours.
function onKey(ev) {
  const extend = ev.shiftKey;
  const ctrl = ev.ctrlKey || ev.metaKey;
  const word = ctrl || ev.altKey;
  const leaving = releaseTab;
  releaseTab = false;
  const page = () =>
    Math.max(1, Math.floor((scroll.clientHeight / Math.max(caret.offsetHeight, 16)) * 0.75));
  switch (ev.key) {
    case "ArrowLeft":
      return command("left", { word, extend }), true;
    case "ArrowRight":
      return command("right", { word, extend }), true;
    case "ArrowUp":
      return moveVertically(false, 1, extend), true;
    case "ArrowDown":
      return moveVertically(true, 1, extend), true;
    case "PageUp":
      return moveVertically(false, page(), extend), true;
    case "PageDown":
      return moveVertically(true, page(), extend), true;
    case "Home":
      return ctrl ? command("docEdge", { end: false, extend }) : command("home", { extend }), true;
    case "End":
      return ctrl ? command("docEdge", { end: true, extend }) : command("end", { extend }), true;
    case "Backspace":
      return command("backspace", { word }), true;
    case "Delete":
      return command("delete", { word }), true;
    case "Enter":
      return command("newline", { shift: ev.shiftKey }), true;
    case "Tab":
      if (leaving || ev.shiftKey || ctrl) return false;
      return command("tab"), true;
    case "Escape":
      return exitBox(), true;
  }
  // Option+\ types « on a Mac.
  if (ev.altKey && !ctrl && (ev.key === "\\" || ev.key === "«")) {
    return command("completeName"), true;
  }
  if (!ctrl || ev.altKey) return false;
  switch (ev.key.toLowerCase()) {
    case "z":
      return command(ev.shiftKey ? "redo" : "undo"), true;
    case "y":
      return command("redo"), true;
    case "a":
      return command("selectAll"), true;
    case "c":
    case "x":
      if (ev.shiftKey) return false;
      return copy(ev.key.toLowerCase() === "x"), true;
  }
  return false;
}

// ---- text size ----

const SIZES = [6, 7, 8, 9, 10, 11, 12, 14, 16, 18, 20, 24, 28, 32, 36, 48, 60, 72];
const DEFAULT_SIZE = 12; // points, as in style.css
let fontSize = DEFAULT_SIZE;

// Sent by `change_text_size` in lib.rs.
function onTextSize(ev) {
  enqueue({
    measures: true,
    run() {
      const at = SIZES.indexOf(fontSize) + { larger: 1, smaller: -1 }[ev.detail];
      const size = ev.detail === "normal" ? DEFAULT_SIZE : SIZES[at];
      if (size) setFontSize(size);
    },
  });
}

// Only on the desktop: in a browser, these keys zoom the whole page.
function onSizeKey(ev) {
  if (!(ev.ctrlKey || ev.metaKey) || ev.altKey) return;
  const detail = { "+": "larger", "=": "larger", "-": "smaller", 0: "normal" }[ev.key];
  if (!detail) return;
  ev.preventDefault();
  onTextSize({ detail });
}

// Keeps the caret in view if it was, and otherwise the line at the top.
function setFontSize(size) {
  fontSize = size;
  goalX = null;
  const { top, bottom } = scroll.getBoundingClientRect();
  const at = caret.getBoundingClientRect();
  const line = Array.from(root.children).find((el) => el.getBoundingClientRect().bottom > top);
  const before = line?.getBoundingClientRect().top;
  scroll.style.setProperty("--em-font-size", `${size}pt`);
  // For `CodeText`, which is outside the editor.
  document.documentElement.style.setProperty("--em-page-font-size", `${size}pt`);
  if (line) scroll.scrollTop += line.getBoundingClientRect().top - before;
  const r = draw();
  if (r && at.bottom > top && at.top < bottom) reveal(r);
}

// The clipboard can only be filled during a copy event, and Rust can't answer
// that fast. So we ask Rust first, and when it replies, start a copy ourselves.
const RICH = "application/x-embeditor";
let clip = null;

function copy(cut) {
  enqueue({
    run() {
      copying = { cut };
      send("copy");
    },
  });
}

function finishCopy(received) {
  const { cut } = copying;
  if (received && fillClipboard(received) && cut) send("deleteSelection");
  copying = null;
  pump();
}

function fillClipboard(received) {
  clip = received;
  // Some browsers copy only if something is selected.
  input.value = " ";
  input.select();
  document.execCommand("copy");
  input.value = "";
  const done = !clip;
  clip = null;
  return done;
}

for (const type of ["copy", "cut"]) {
  input.addEventListener(type, (ev) => {
    ev.preventDefault();
    if (!clip) return copy(type === "cut"); // from a menu, say
    ev.clipboardData.setData("text/plain", clip.plain);
    ev.clipboardData.setData(RICH, clip.rich);
    clip = null;
  });
}

input.addEventListener("paste", (ev) => {
  ev.preventDefault();
  const rich = ev.clipboardData.getData(RICH);
  const plain = ev.clipboardData.getData("text/plain");
  if (rich || plain) return command("paste", { rich, plain });
  const file = Array.from(ev.clipboardData.files).find((f) => f.type.startsWith("image/"));
  if (file) pasteImage(file, file.name);
  // On Linux, a desktop app's web view leaves images out of the event. (In a
  // browser, asking this way would make it ask the user for permission.)
  else if (window.ipc) pasteImageFromSystem();
});

async function pasteImageFromSystem() {
  for (const item of (await navigator.clipboard?.read()) ?? []) {
    const type = item.types.find((t) => t.startsWith("image/"));
    if (type) return pasteImage(await item.getType(type), "");
  }
}

function pasteImage(blob, name) {
  const reader = new FileReader();
  reader.onload = () => {
    const data = reader.result.slice(reader.result.indexOf(",") + 1);
    command("pasteImage", { name, mime: blob.type, data });
  };
  reader.readAsDataURL(blob);
}

// Take whatever the browser put in the textarea.
function takeInput() {
  const text = input.value;
  input.value = "";
  if (text) command("text", { text });
}

input.addEventListener("keydown", (ev) => {
  // 229 is a key the input method is handling.
  if (ev.isComposing || ev.keyCode === 229) return;
  if (onKey(ev)) ev.preventDefault();
});
input.addEventListener("input", (ev) => {
  if (!ev.isComposing && !composing) takeInput();
});
input.addEventListener("compositionstart", () => {
  composing = true;
  input.classList.add("em-composing");
});
input.addEventListener("compositionend", () => {
  composing = false;
  input.classList.remove("em-composing");
  takeInput();
});
window.addEventListener("embeditor-text-size", onTextSize);
// These work wherever the focus is.
if (window.ipc) window.addEventListener("keydown", onSizeKey);
input.addEventListener("focus", () => scroll.classList.add("em-focused"));
input.addEventListener("blur", () => scroll.classList.remove("em-focused"));

const mouse = (type, ev, args) => {
  const [x, y] = [ev.clientX, ev.clientY];
  enqueue({
    measures: true,
    drag: type === "drag",
    run() {
      goalX = null;
      send(type, { pos: hit(x, y), ...args });
    },
  });
};
let dragging = false;
content.addEventListener("pointerdown", (ev) => content.setPointerCapture(ev.pointerId));
content.addEventListener("mousedown", (ev) => {
  // Keep the browser from moving focus or starting its own selection.
  ev.preventDefault();
  input.focus({ preventScroll: true });
  if (ev.button !== 0) return;
  dragging = ev.detail < 2;
  if (dragging) mouse("press", ev, { extend: ev.shiftKey });
  else mouse(ev.detail === 2 ? "selectWord" : "selectLine", ev);
});
content.addEventListener("pointermove", (ev) => {
  if (dragging && ev.buttons & 1) mouse("drag", ev);
});

// ---- messages from Rust ----

for (;;) {
  const message = await dioxus.recv();
  if (!message) break; // the component has gone away
  if (message.type === "clip") {
    finishCopy(message.clip);
  } else if (message.type === "image") {
    const bytes = Uint8Array.from(atob(message.data), (c) => c.charCodeAt(0));
    images.set(message.key, URL.createObjectURL(new Blob([bytes], { type: message.mime })));
    showImages();
  }
}
changes.disconnect();
resizes.disconnect();
document.fonts.removeEventListener("loadingdone", draw);
window.removeEventListener("embeditor-text-size", onTextSize);
window.removeEventListener("keydown", onSizeKey);
images.forEach((url) => URL.revokeObjectURL(url));
