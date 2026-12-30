window.mateGet=key=>localStorage.getItem(key)||"";
window.mateSet=(key,value)=>localStorage.setItem(key,value);
// Older WebView2 versions deliver mouse events instead of handling app-region natively.
document.addEventListener("mousedown",e=>{
  if(e.button!==0 || e.defaultPrevented) return;
  const startup=e.target===document.body && !document.querySelector("header");
  if(!startup && !e.target.matches(".dragbar, .chat.screen, .chat.home .conversation, .drawer, .drawer>.row, .drawer>.list")) return;
  e.preventDefault();
  const op=e.detail===2 ? "size" : "drag";
  window.__TAURI__.core.invoke("chrome",{input:{op}}).catch(window.showNotice);
},true);
document.addEventListener("click",event=>{
  const link=event.target.closest?.(".reply a");
  if(!link)return;
  event.preventDefault();
  if(event.target.matches("img"))return;
  if(link.protocol==="https:")window.__TAURI__.core.invoke("workspace",{input:{op:"source",text:link.href}}).catch(window.showNotice);
});
window.sendChat=async(input,onDelta)=>{
  const {Channel,invoke}=window.__TAURI__.core;
  const deltas=new Channel();
  deltas.onmessage=({result,text})=>onDelta(result,text);
  try {
    return await invoke("send_message",{input,deltas});
  } finally {
    // A queued packet can arrive after the Wasm callback is released.
    deltas.onmessage=()=>{};
  }
};
window.clockText=()=>{const d=new Date();return [d.getHours(),d.getMinutes()].map(n=>String(n).padStart(2,"0")).join(":")};
window.firstDay=()=>{
  if(localStorage.week)return Number(localStorage.week);
  const locale=new Intl.Locale(navigator.language);
  return (locale.getWeekInfo?.().firstDay||locale.weekInfo?.firstDay||1)%7;
};
const notifications = document.getElementById("notifications");
// Leave space for the stack when the native Dots view covers the client.
new ResizeObserver(() => {
  const height = notifications.offsetHeight;
  window.__TAURI__?.core.invoke("chrome", {
    input: { op: "notice_height", id: height ? height + 12 : 0 }
  }).catch(console.warn);
}).observe(notifications);

window.showNotice = message => {
  const box = notifications;
  if (!message || !box) return;
  const item = document.createElement("button");
  item.className = "glass toast";
  item.title = "Закрыть уведомление";
  item.textContent = message;
  let timer;
  const pause = () => clearTimeout(timer);
  const close = () => { pause(); item.remove(); };
  const resume = () => {
    pause();
    if (!document.hidden && !item.matches(":hover, :focus")) timer = setTimeout(close, 8000);
  };
  item.onclick = close;
  item.onmouseenter = item.onfocus = pause;
  item.onmouseleave = item.onblur = resume;
  box.append(item);
  box.scrollTop = box.scrollHeight;
  resume();
};
document.addEventListener("visibilitychange", () => {
  for (const item of document.querySelectorAll("#notifications .toast")) item.onblur();
});
window.addEventListener("error", event => {
  if (event.message) window.showNotice("Ошибка интерфейса · " + event.message);
});
window.addEventListener("unhandledrejection", event => {
  window.showNotice(event.reason?.message || "Не удалось выполнить действие");
});

window.addEventListener("contextmenu", event => event.preventDefault(), true);

// Popovers sit outside the scrolling thread. Flip them near the window edges.
function bindReplyActions(thread, menu) {
  let trigger, tip;
  function place(panel, anchor, above) {
    const r = anchor.getBoundingClientRect();
    const w = panel.offsetWidth, h = panel.offsetHeight;
    const x = above ? r.right - w : r.left;
    const top = r.top - h - 4, bottom = r.bottom + 4;
    const y = (above ? top >= 8 : bottom + h > innerHeight - 8) ? top : bottom;
    panel.style.left = Math.max(8,Math.min(x,innerWidth-w-8))+"px";
    panel.style.top = Math.max(8,Math.min(y,innerHeight-h-8))+"px";
  }
  function hideTip() {
    if (tip?.isConnected) tip.hidePopover();
    tip = null;
  }
  function showTip(e) {
    const anchor = e.target.closest(".usage");
    if (!anchor || anchor.contains(e.relatedTarget) || menu.matches(":popover-open")) return;
    hideTip();
    tip = anchor.querySelector(".usage-tip");
    tip.showPopover();
    place(tip,anchor,true);
  }
  for (const event of ["mouseover","focusin"]) thread.addEventListener(event,showTip);
  for (const event of ["mouseout","focusout"]) thread.addEventListener(event,e=>{
    const anchor = e.target.closest(".usage");
    if (anchor && !anchor.contains(e.relatedTarget)) hideTip();
  });
  thread.addEventListener("click",e=>{
    const button = e.target.closest(".reply-more");
    if (button) trigger = button;
  });
  menu.addEventListener("beforetoggle",e=>{
    const opening = e.newState === "open";
    trigger?.setAttribute("aria-expanded",String(opening));
    if (opening) hideTip();
  });
  const close = ()=>{
    hideTip();
    if (menu.matches(":popover-open")) menu.hidePopover();
  };
  function reposition() {
    if (!tip && !menu.matches(":popover-open")) return;
    const bounds = thread.getBoundingClientRect();
    const align = (panel,anchor,above)=>{
      const rect = anchor.getBoundingClientRect();
      if (!anchor.isConnected || rect.bottom < bounds.top || rect.top > bounds.bottom) {
        panel.hidePopover();
        if (above) tip = null;
      } else {
        place(panel,anchor,above);
      }
    };
    if (tip?.isConnected) align(tip,tip.parentElement,true);
    if (trigger && menu.matches(":popover-open")) align(menu,trigger,false);
  }
  new ResizeObserver(reposition).observe(menu);
  thread.addEventListener("scroll",reposition,{passive:true});
  window.addEventListener("resize",reposition);
  document.addEventListener("keydown",e=>{
    if (e.key==="Escape" && (tip || menu.matches(":popover-open"))) {
      e.preventDefault();
      close();
    }
  });
}

// The Wasm UI mounts asynchronously. Bind once, after its controls exist.
const mount = new MutationObserver(() => {
  const byId = id => document.getElementById(id);
  if (!byId("wall-file")) return;
  mount.disconnect();
  bindReplyActions(document.querySelector(".chat .thread"),byId("reply-menu"));
  if (document.querySelector(".pin-list")) window.setupDesktopWidgets?.();
  const settings=document.querySelector(".settings");
  // Keep the blocking wheel listener off the chat so WebView can scroll it natively.
  settings.addEventListener("wheel",scrollSettings,{passive:false});
  const side=settings.querySelector("aside");
  const reduced=()=>matchMedia("(prefers-reduced-motion: reduce)").matches;
  function highlight(){
    if(settings.hidden)return;
    const buttons=[...side.querySelectorAll(".subnav:not([hidden]) button")];
    if(!buttons.length)return;
    const bottom=settings.scrollHeight-settings.scrollTop-settings.clientHeight<2 && settings.scrollTop>1;
    const current=bottom?buttons.at(-1):buttons.findLast(btn=>byId(btn.dataset.jump).getBoundingClientRect().top<=175)||buttons[0];
    for(const button of buttons)button.classList.toggle("here",button===current);
    const center=current.offsetTop+current.offsetHeight/2;
    current.parentElement.style.setProperty("--marker-y",center+"px");
  }
  const subnavSize=new ResizeObserver(highlight);
  side.querySelectorAll("[data-jump]").forEach(button=>subnavSize.observe(button));
  settings.addEventListener("scroll",highlight,{passive:true});
  side.addEventListener("click",event=>{
    const item=event.target.closest("[data-jump]");
    if(!item)return;
    const target=byId(item.dataset.jump);
    scrolling.delete(settings);
    settings.scrollTo({top:Math.max(0,settings.scrollTop+target.getBoundingClientRect().top-135),behavior:reduced()?"instant":"smooth"});
  });
  let lastCategory=0;
  const switchSection=()=>{
    const tabs=[...side.querySelectorAll(".category")];
    const current=tabs.findIndex(b=>b.classList.contains("active"));
    if(current!==lastCategory&&!settings.hidden&&!reduced()){
      const y=current>lastCategory?26:-26;
      settings.querySelector(".content").animate([{transform:"translateY("+y/3+"px)"},{transform:"translateY(0)"}],{duration:150,easing:"ease-out"});
    }
    lastCategory=current;
    scrolling.delete(settings);
    settings.scrollTop=0;
    requestAnimationFrame(highlight);
  };
  new MutationObserver(switchSection).observe(settings.querySelector("h2"),{childList:true,subtree:true,characterData:true});
  new MutationObserver(switchSection).observe(settings,{attributes:true,attributeFilter:["hidden"]});
  highlight();
  const photo = byId("wall-photo");
  const file = byId("wall-file");

  const wall=document.querySelector(".wall");
  const pool=document.createElement("div");
  pool.className="pool";
  wall.append(pool);
  // Avoid recompositing the full-screen blurred gradient while the chat moves.
  let resumePool;
  document.querySelector(".chat .thread").addEventListener("scroll",()=>{
    if(pool.hidden)return;
    if(!resumePool)pool.classList.add("paused");
    clearTimeout(resumePool);
    resumePool=setTimeout(()=>{
      pool.classList.remove("paused");
      resumePool=undefined;
    },180);
  },{passive:true});
  for(let n=0;n<12;n++){
    const drop=document.createElement("b");
    drop.style.cssText="left:"+((n*37)%109-13)+"%;width:"+(15+n*13%21)+"vmax;animation-duration:"+(17+n*7%16)+"s;animation-delay:-"+(n*8+5)+"s";
    pool.append(drop);
  }
  document.addEventListener("click", e=>{
    for(const menu of document.querySelectorAll(".thinking, .location details, .tool-picker")){
      if(!menu.contains(e.target) || e.target.closest(".choices button,.place button,.tool-mode,.tool-settings-link")) menu.open=false;
      const nested=menu.querySelector(".models");
      if(nested && (!menu.open || !e.target.closest(".models"))) nested.open=false;
    }
  });
  document.addEventListener("keydown",e=>{
    if(e.key!=="Escape" || e.defaultPrevented || e.isComposing || document.querySelector("dialog[open]"))return;
    const widget=document.querySelector(".desktop:not([hidden]) > .shade");
    if(widget){
      e.preventDefault();
      widget.click();
      return;
    }
    document.querySelectorAll("details[open]").forEach(m=>m.open=false);
    document.querySelector(".screen:not([hidden]) .catalog.expanded>button")?.click();
  });
  const api=(op,name="",data="")=>window.__TAURI__.core.invoke("background",{op,name,data});
  const mode=byId("wall-mode"), fit=byId("wall-fit"), delay=byId("wall-delay"), color=byId("wall-color");
  const gallery=byId("gallery"), preview=byId("wall-preview");
  let names=[], selected=localStorage.wallName, timer, version=0;
  mode.value=localStorage.wallMode || (localStorage.wallPhoto?"photo":"gradient");
  fit.value=localStorage.wallFit || "cover";
  delay.value=localStorage.wallDelay || "600";
  color.value=localStorage.wallColor || "#242a38";
  function display(){
    clearInterval(timer);
    const pictures=["photo","slide"].includes(mode.value);
    byId("wall-fit").parentElement.hidden=!pictures;
    byId("palette").hidden=mode.value!=="solid";
    byId("slide-speed").hidden=mode.value!=="slide";
    wall.style.background=mode.value==="solid"?color.value:"";
    pool.hidden=mode.value!=="gradient";
    photo.hidden=!pictures || !photo.hasAttribute("src");
    photo.style.objectFit=fit.value;
    preview.style.background=wall.style.background || "";
    if(!photo.hidden){
      preview.style.backgroundImage='url("'+photo.src+'")';
      preview.style.backgroundSize=({fill:"100% 100%",none:"auto"})[fit.value]||fit.value;
    }
    for(const item of gallery.children)item.classList.toggle("active",pictures && item.title===selected);
    Object.assign(localStorage,{wallMode:mode.value,wallFit:fit.value,wallColor:color.value,wallDelay:delay.value});
    if(mode.value==="slide" && names.length>1)
      timer=setInterval(()=>select(names[(names.indexOf(selected)+1)%names.length]),Number(delay.value)*1000);
  }
  async function select(name){
    const token=++version;
    try{
      const url=await api("read",name);
      const img=new Image();
      img.src=url;
      await img.decode();
      if(token!==version)return;
      photo.src=url;
      localStorage.wallName=selected=name;
      display();
    }catch{window.showNotice("Не удалось открыть "+name)}
  }
  async function populate(){
    names=await api("list");
    gallery.replaceChildren();
    for(const name of names){
      const button=document.createElement("button"),img=new Image();
      button.title=name;
      button.onclick=()=>{if(mode.value!=="slide")mode.value="photo";select(name)};
      img.alt=name;
      button.append(img);
      gallery.append(button);
      thumbs.observe(button);
    }
    if(!names.includes(selected))selected=names[0];
    if(selected && !photo.hasAttribute("src"))await select(selected);
    display();
  }
  const thumbs=new IntersectionObserver(async entries=>{
    for(const {target,isIntersecting} of entries){
      if(!isIntersecting)continue;
      thumbs.unobserve(target);
      try{target.firstChild.src=await api("read",target.title)}catch{target.remove()}
    }
  });
  for(const field of [mode,fit,color,delay])field.oninput=display;
  file.onchange=async()=>{
    const image=file.files[0];
    file.value="";
    if(!image)return;
    if(!["image/jpeg","image/png","image/webp"].includes(image.type)||image.size>20971520)
      return window.showNotice("Выберите JPEG, PNG или WebP до 20 МБ.");
    file.disabled=true;
    try{
      (await createImageBitmap(image)).close();
      const url=await new Promise((resolve,reject)=>{
        const reader=new FileReader();
        reader.onload=()=>resolve(reader.result);
        reader.onerror=reject;
        reader.readAsDataURL(image);
      });
      const name=await api("import",image.name,url.split(",")[1]);
      await populate();
      if(mode.value!=="slide")mode.value="photo";
      await select(name);
    }catch(e){window.showNotice("Не удалось сохранить фото. "+String(e))}
    finally{file.disabled=false}
  };
  async function init(){
    if(localStorage.wallPhoto && !selected){
      photo.src=localStorage.wallPhoto;
      try{
        selected=await api("import","Мой фон.webp",photo.src.split(",")[1]);
        localStorage.wallName=selected;
        localStorage.removeItem("wallPhoto");
      }catch{window.showNotice("Старое фото осталось в локальном хранилище")}
    }
    display();
    await populate();
  }
  init().catch(e=>window.showNotice(String(e)));
});
mount.observe(document.body,{childList:true,subtree:true});

// A critically damped spring keeps velocity continuous across wheel events.
const scrolling=new WeakMap();
function scrollSettings(e){
  if(e.ctrlKey||e.shiftKey||!e.cancelable||!e.deltaY||Math.abs(e.deltaX)>Math.abs(e.deltaY)||
     matchMedia("(prefers-reduced-motion: reduce)").matches)return;
  const el=e.composedPath().find(n=>n instanceof HTMLElement && n.scrollHeight>n.clientHeight+1 &&
     /auto|scroll/.test(getComputedStyle(n).overflowY) &&
     (e.deltaY<0?n.scrollTop>0:n.scrollTop<n.scrollHeight-n.clientHeight-1));
  if(!el||el.matches("textarea,input,select"))return;
  e.preventDefault();
  const s=scrolling.get(el)||{pos:el.scrollTop,target:el.scrollTop,v:0,prev:performance.now()};
  const delta=e.deltaY*(e.deltaMode===1?20:e.deltaMode===2?el.clientHeight:1);
  if(delta*(s.target-s.pos)<0){s.target=s.pos;s.v=0}
  const dest=x=>Math.min(el.scrollHeight-el.clientHeight,Math.max(0,x));
  s.target=dest(s.target+delta);
  if(scrolling.has(el))return;
  scrolling.set(el,s);
  function frame(t){
    if(scrolling.get(el)!==s)return;
    if(!el.clientHeight||Math.abs(el.scrollTop-s.pos)>2){scrolling.delete(el);return}
    const dt=Math.max(.001,Math.min(.045,(t-s.prev)/1000));
    s.prev=t;
    s.target=dest(s.target);
    const w=19, offset=s.pos-s.target, c=s.v+w*offset, decay=Math.exp(-w*dt);
    s.pos=dest(s.target+(offset+c*dt)*decay);
    s.v=(s.v-c*w*dt)*decay;
    if(Math.abs(s.target-s.pos)<.5&&Math.abs(s.v)<10){el.scrollTop=s.target;scrolling.delete(el);return}
    el.scrollTop=s.pos;
    requestAnimationFrame(frame);
  }
  requestAnimationFrame(frame);
}
document.addEventListener("pointerdown",e=>{
  for(const node of e.composedPath())scrolling.delete(node);
},true);

// Labels normally forward clicks anywhere in the row to their control.
document.addEventListener("click",e=>{
  const label=e.target.closest("label");
  if(label?.querySelector("select")&&!e.target.closest("select,option"))e.preventDefault();
  const file=e.target.closest(".preview-file,.attachment,.reply img");
  if(!file || e.target.closest(".attachment button"))return;
  if(file.dataset.photo){
    file.onerror=()=>{file.removeAttribute("src");window.showNotice("Не удалось загрузить фото")};
    file.onload=()=>{delete file.dataset.photo};
    file.src=file.dataset.photo;
    return;
  }
  const src=file.matches("img")?file.src:file.querySelector("img")?.src;
  const data=file.dataset.text;
  if(!src&&!data)return;
  const dialog=document.createElement("dialog");
  dialog.className="file-view";
  dialog.innerHTML='<div><strong></strong><button aria-label="Закрыть">×</button></div><section></section>';
  dialog.querySelector("strong").textContent=file.title||file.alt||"Фото";
  const pane=dialog.querySelector("section");
  if(src){
    const image=new Image();
    image.referrerPolicy="no-referrer";
    image.src=src;
    image.alt=file.title;
    image.onclick=()=>pane.classList.toggle("zoomed");
    pane.append(image);
  }else{
    const pre=document.createElement("pre");
    pre.textContent=new TextDecoder().decode(Uint8Array.from(atob(data.split(",")[1]),c=>c.charCodeAt(0)));
    pane.append(pre);
  }
  dialog.querySelector("button").onclick=()=>dialog.close();
  dialog.onclick=ev=>{if(ev.target===dialog||ev.target===pane)dialog.close()};
  dialog.onclose=()=>dialog.remove();
  document.body.append(dialog);
  dialog.showModal();
});

window.mateDialog = (title, initial, mode) => new Promise(resolve => {
  const box = document.createElement("dialog");
  box.className = "mate-dialog";
  box.setAttribute("aria-labelledby","dialog-title");
  box.innerHTML = `<form><h3 id="dialog-title"></h3>
    <input autocomplete="off" aria-labelledby="dialog-title" aria-describedby="field-help">
    <small id="field-help" role="status"></small>
    <div><button type="button">Отмена</button><button type="submit" class="primary"></button></div></form>`;
  const input = box.querySelector("input"), help = box.querySelector("small");
  const cancel = box.querySelector("button"), submit = box.querySelector(".primary");
  const deleting = mode==="delete";
  const access = mode==="access";
  box.querySelector("h3").textContent=title;
  input.hidden=deleting || access;
  input.value=initial;
  input.placeholder=mode==="list"?"Например, Покупки":"Название";
  submit.textContent=access?"Разрешить":deleting?"Удалить":mode==="list"?"Создать":"Сохранить";
  submit.classList.toggle("danger",deleting);
  help.textContent=deleting?"Это действие нельзя отменить.":"";
  if(access) help.textContent="Полный доступ сохранится для этого чата даже после перезапуска, пока вы не смените режим. ИИ сможет без подтверждений использовать интернет, читать текст и создавать файлы за пределами выбранной папки, видеть экран и управлять ПК. Данные получит выбранная модель. Запрещённые инструменты и исключённые пути останутся закрыты.";
  let result=null;
  cancel.onclick=()=>box.close();
  box.onclick=e=>{if(e.target===box)box.close()};
  box.onkeydown=e=>e.stopPropagation();
  box.querySelector("form").onsubmit=e=>{
    e.preventDefault();
    let value=input.value.trim();
    if(!input.hidden && !value){
      help.textContent="Введите название";
      help.className="error";input.focus();return;
    }
    result=value;
    box.close();
  };
  box.onclose=()=>{box.remove();resolve(result)};
  document.body.append(box);
  box.showModal();
  if(input.hidden) cancel.focus(); else {input.focus();input.select()}
});
