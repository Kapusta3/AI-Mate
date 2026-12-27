const index = window.widgetIndex;
const channel = new BroadcastChannel("desktop-widget-" + index);
const card = document.getElementById("card");
const css = document.createElement("link");
css.rel = "stylesheet";
document.head.append(css);
card.dataset.widget = index;
channel.onmessage = ({data}) => {
  if (!css.href) css.href = data.css;
  card.innerHTML = data.content;
  const heading = card.querySelector(":scope > strong");
  if (heading) heading.hidden = index === 8 || index === 9;
};
channel.postMessage("ready");
const act = (action,offset=null) => window.__TAURI__.core.invoke("widget_action", {action,offset});
const grip = document.getElementById("move");
let offset;
grip.onpointerdown = e => {
  if (e.button !== 0) return;
  grip.setPointerCapture(e.pointerId);
  offset = [e.clientX,e.clientY].map(v=>Math.round(v*devicePixelRatio));
};
grip.onpointermove = grip.onpointerup = e => {
  if (offset && grip.hasPointerCapture(e.pointerId)) act("drag",offset);
};
grip.onlostpointercapture = () => { offset = null; };
document.getElementById("remove").onclick = () => act("unpin");
card.title = "Открыть в AI Mate";
card.onclick = () => act("open");
document.oncontextmenu = e => e.preventDefault();
