(() => {
  const request = (op, text="") => window.__TAURI__.core.invoke("workspace",{input:{op,text}});
  const field = (tag, text, cls="") => {
    const el = document.createElement(tag);
    el.textContent = text;
    el.className = cls;
    return el;
  };
  function signal(input, value) {
    input.value = JSON.stringify(value);
    input.dispatchEvent(new Event("change",{bubbles:true}));
  }

  class CityPicker extends HTMLElement {
    connectedCallback() {
      this.innerHTML = `<input type="search" aria-label="Город" autocomplete="off" placeholder="Найти город">
        <section aria-live="polite">Введи хотя бы две буквы</section>`;
      const input = this.firstChild, results = this.querySelector("section");
      let version=0;
      input.oninput = () => {
        clearTimeout(this.timer);
        const query=input.value.trim(), token=++version;
        results.textContent = query.length<2 ? "Введи хотя бы две буквы" : "Ищем…";
        if(query.length<2) return;
        this.timer=setTimeout(async()=>{
          try {
            const cities=await request("cities",query);
            if(token!==version || !this.isConnected) return;
            results.textContent=cities.length?"":"Города не найдены";
            for(const city of cities) {
              const row=field("button",city.name);
              row.append(field("small",[city.admin1,city.country].filter(Boolean).join(", ")));
              row.onclick=()=>signal(this.parentElement.querySelector("[type=hidden]"),[city.id,city.name]);
              results.append(row);
            }
          } catch {
            if(token===version) results.textContent="Не удалось загрузить список городов";
          }
        },300);
      };
      this.closest("details").ontoggle=e=>{if(e.target.open)input.focus()};
    }
    disconnectedCallback(){clearTimeout(this.timer)}
  }
  customElements.define("city-picker",CityPicker);

  // The same contract runs in a worker for file widgets and locally for the builder.
  class Widget {
    constructor() {
      if(new.target===Widget || this.render===Widget.prototype.render)
        throw Error("Нужен подкласс Widget с методом render");
    }
    render() {throw Error("render")}
  }
  const registry = new Map();
  function loadClass(id, source) {
    // A file contains a single class expression. Never run its code in the main webview.
    const code = `${Widget.toString()}
      const Type = ${source}
      if (!(Type.prototype instanceof Widget)) throw Error("Ожидается extends Widget");
      const widget = new Type();
      onmessage = async ({data})=>{
        try {postMessage({view:await widget.render(data.feed,data.choice)})}
        catch(error){postMessage({error:String(error)})}
      };
      postMessage({title:Type.title,icon:Type.icon,source:Type.source,interval:Type.interval});
    `;
    return new Promise((resolve,reject)=>{
      const url=URL.createObjectURL(new Blob([code],{type:"text/javascript"}));
      const worker=new Worker(url);
      URL.revokeObjectURL(url);
      const fail=()=>{worker.terminate();reject(Error("Ошибка виджета "+id))};
      const timeout=setTimeout(fail,4000);
      worker.onerror=fail;
      worker.onmessage=({data})=>{
        clearTimeout(timeout);
        if(!data || typeof data.title!=="string" || !data.title.trim()) return fail();
        resolve({id,title:data.title.slice(0,60),icon:String(data.icon||"").slice(0,2),
          source:data.source,interval:Math.max(15,Number(data.interval)||60),worker});
      };
    });
  }

  class Card extends Widget {
    constructor(options){super();this.options=options}
    render(){
      const {kind,body,date}=this.options;
      if(kind==="text") return {value:body};
      if(kind==="progress"){
        const {current,goal}=this.options;
        return {value:current+" / "+goal,caption:body,progress:current/Math.max(1,goal)};
      }
      if(kind==="countdown"){
        const days=Math.round((Date.parse(date+"T00:00")-new Date().setHours(0,0,0,0))/86400000);
        return {value:days===0?"Сегодня":Math.abs(days)+" дн."+(days<0?" назад":""),caption:body};
      }
      return {value:new Date().toLocaleTimeString("ru-RU",{hour:"2-digit",minute:"2-digit"}),caption:body};
    }
  }
  function registerCard(id,options){
    const model=registry.get(id)||{id};
    model.title=options.title;
    model.icon=String(options.icon||"").slice(0,2);
    model.card=new Card(options);
    model.interval=15;
    registry.set(id,model);
    render(model);
  }
  const catalog=()=>[...registry.values()].map(({id,title,icon})=>[id,title,icon]);
  window.loadWidgets=async()=>{
    try {
      const files=await request("widget_files");
      await Promise.all(Object.entries(files).map(async([name,code])=>{
        try {
          if(name.endsWith(".json")){
            const card=JSON.parse(code);
            const key=name.slice("custom/".length,-5);
            if(!/^[a-z0-9_-]{1,64}$/i.test(key) || !card.title?.trim()
                || !["text","clock","countdown","progress"].includes(card.kind)) throw Error();
            registerCard("card:"+key,card);
          }else{
            const id="file:"+name.replace(/\.js$/,"");
            registry.set(id,await loadClass(id,code));
          }
        } catch {window.showNotice("Не удалось открыть виджет "+name)}
      }));
    } catch {window.showNotice("Не удалось прочитать папку виджетов")}
    return JSON.stringify(catalog());
  };

  function render(model){
    if(model.card) model.view=model.card.render();
    for(const host of model.hosts||[]) host.draw();
  }
  async function refresh(model,force=false){
    if(model.pending || !model.hosts?.size) return;
    if(![...model.hosts].some(h=>!h.closest("[hidden]") || localStorage["desktopPin"+h.closest("[data-widget]")?.dataset.widget]==="1")) return;
    if(!force && Date.now()<model.next) return;
    model.next=Date.now()+model.interval*1000;
    if(model.card) return render(model);
    model.pending=true;
    const finish=view=>{
      clearTimeout(model.timer);
      model.pending=false;
      model.view=view;
      render(model);
    };
    try {
      // Only public feeds are available to extensions.
      if(model.source && !["ss14","rates"].includes(model.source)) throw Error("Неизвестный источник");
      if(model.source) model.feed=await request(model.source);
      model.worker.onmessage=({data})=>{
        const view=data?.view;
        const rows=items=>Array.isArray(items)?items.filter(Array.isArray):[];
        finish(view?{...view,choices:rows(view.choices),details:rows(view.details)}:{value:"Ошибка виджета"});
      };
      model.worker.onerror=()=>finish({value:"Ошибка виджета"});
      model.timer=setTimeout(()=>{
        model.worker.terminate();
        finish({value:"Нет ответа от виджета"});
      },4000);
      model.worker.postMessage({feed:model.feed,choice:localStorage[model.id]||""});
    } catch(e){finish({value:"Нет данных",caption:String(e)})}
  }
  setInterval(()=>registry.forEach(model=>refresh(model)),1500);
  class WidgetView extends HTMLElement {
    connectedCallback(){
      this.model=registry.get(this.getAttribute("name"));
      if(!this.model)return;
      (this.model.hosts??=new Set()).add(this);
      if(this.hasAttribute("expanded")){
        this.innerHTML=`<section></section><div class="widget-controls">
          <input type="search" placeholder="Поиск по названию или адресу" aria-label="Поиск">
          <div class="widget-choices"></div><button class="pill">Обновить</button></div>`;
        this.querySelector("input").oninput=()=>this.draw();
        this.querySelector("button").onclick=()=>this.model.card?editCard(this.model.id):refresh(this.model,true);
      }
      this.draw();
      refresh(this.model);
    }
    disconnectedCallback(){this.model?.hosts.delete(this)}
    draw(){
      const model=this.model, {value,caption,progress,details=[],choices=[]}=model.view||{value:"Загрузка…"};
      const panel=this.hasAttribute("expanded"), body=panel?this.firstChild:this;
      body.replaceChildren(field("b",value,"widget-value"),field("p",caption||""));
      if(progress!=null){
        const bar=document.createElement("progress");
        bar.value=progress;
        body.append(bar);
      }
      if(!panel)return;
      for(const [label,text] of details) {
        const row=field("div",label);
        row.append(field("b",text));
        body.append(row);
      }
      const input=this.querySelector("input"), list=this.querySelector(".widget-choices");
      input.hidden=list.hidden=!choices.length;
      this.querySelector(".pill").textContent=model.card?"Редактировать":"Обновить";
      const query=input.value.trim().toLowerCase();
      list.replaceChildren();
      for(const [key,name,count] of choices){
        if(!(name+" "+key).toLowerCase().includes(query)) continue;
        const row=field("button",name);
        row.title=key;
        row.append(field("b",count??""));
        row.classList.toggle("active",key===localStorage[model.id]);
        row.onclick=()=>{
          localStorage[model.id]=key;
          model.worker.postMessage({feed:model.feed,choice:key});
        };
        list.append(row);
      }
      if(!list.children.length)list.textContent="Ничего не найдено";
    }
  }
  customElements.define("widget-view",WidgetView);

  function editCard(id){
    const saved=registry.get(id)?.card?.options;
    const dialog=document.createElement("dialog");
    dialog.className="mate-dialog widget-builder";
    dialog.innerHTML=`<form><h3>Конструктор виджета</h3>
      <label>Название<input name="title" required maxlength="45" placeholder="Мой виджет"></label>
      <label>Вид карточки<select name="kind"><option value="text">Текст</option>
      <option value="countdown">Дни до события</option><option value="clock">Время с подписью</option><option value="progress">Прогресс цели</option></select></label>
      <input type="date" name="date" aria-label="Дата события">
      <fieldset>
        <label>Выполнено<input type="number" name="current" required value="0" min="0" max="99999999"></label>
        <label>Цель<input type="number" name="goal" required value="10" min="1" max="99999999"></label></fieldset>
      <textarea name="body" placeholder="Текст или подпись" maxlength="400" rows="2"></textarea>
      <section><strong></strong><b></b><small></small><progress></progress></section><output role="status"></output>
      <div><button type="button">Отмена</button><button class="primary">Сохранить</button></div>
      </form>`;
    const form=dialog.firstChild, {title,kind,body,date,goal,current}=form.elements;
    if(saved) for(const el of [title,kind,body,date,goal,current]) el.value=saved[el.name]??el.value;
    const options=()=>({title:title.value.trim(),kind:kind.value,body:body.value.trim(),date:date.value,
      goal:Number(goal.value),current:Number(current.value),
      icon:{text:"",countdown:"",clock:"",progress:""}[kind.value]});
    form.oninput=()=>{
      date.hidden=kind.value!=="countdown";
      date.required=!date.hidden;
      form.querySelector("fieldset").hidden=kind.value!=="progress";
      goal.disabled=current.disabled=form.querySelector("fieldset").hidden;
      title.setCustomValidity(title.value.trim()?"":"Введи название");
      body.setCustomValidity(kind.value!=="text"||body.value.trim()?"":"Введи текст");
      const view=new Card(options()).render();
      form.querySelector("strong").textContent=title.value||"Мой виджет";
      form.querySelector("b").textContent=date.required&&!date.value?"Выбери дату":view.value;
      form.querySelector("small").textContent=view.caption||"";
      const bar=form.querySelector("progress");
      bar.hidden=view.progress==null;
      bar.value=view.progress||0;
    };
    form.oninput();
    form.onsubmit=async e=>{
      e.preventDefault();
      id ||= "card:"+crypto.randomUUID();
      const card=options(), submit=form.querySelector(".primary");
      submit.disabled=true;
      try{
        await window.__TAURI__.core.invoke("workspace",{input:{
          op:"save_card",arg:id.slice(5),text:JSON.stringify(card)
        }});
        registerCard(id,card);
        signal(document.getElementById("register-widget"),[catalog(),id]);
        dialog.close();
      }catch(error){
        form.querySelector("output").textContent="Не удалось сохранить виджет. "+String(error);
        submit.disabled=false;
      }
    };
    form.querySelector("button").onclick=()=>dialog.close();
    dialog.onclose=()=>dialog.remove();
    document.body.append(dialog);
    dialog.showModal();
  }
  window.createWidget=()=>editCard();
})();

// Mirror only the selected tiles. Their data and actions stay in the main view.
window.setupDesktopWidgets = function () {
  document.getElementById("widgets-toggle").onclick = () => document.getElementById("open-catalog").click();
  const timers = new Map();
  window.saveWidgetPosition = (index,x,y) => {
    clearTimeout(timers.get(index));
    timers.set(index,setTimeout(()=>localStorage["desktopPos"+index]=JSON.stringify([x,y]),150));
  };
  window.openDesktopWidget = index => document.querySelector('[data-open-widget="'+index+'"]').click();
  const pins = new Map();
  window.unpinDesktopWidget = index => pins.get(index)?.(false);
  function attach(button) {
    const index = Number(button.dataset.pin);
    if(pins.has(index))return;
    const key = "desktopPin"+index;
    const tile = document.querySelector('.tile[data-widget="'+index+'"]');
    if(!tile)return;
    let channel, pending = false, previous;
    const send = () => {
      const content = tile.innerHTML;
      if (!channel || content === previous) return;
      previous = content;
      channel.postMessage({content,css:document.querySelector('link[rel="stylesheet"]').href});
    };
    const observer = new MutationObserver(send);
    const change = async (show, restore=false) => {
      if (pending) return;
      pending = true;
      try {
        if (show) {
          channel = new BroadcastChannel("desktop-widget-"+index);
          channel.onmessage = () => {
            previous = null;
            send();
            observer.observe(tile,{childList:true,attributes:true,characterData:true,subtree:true});
          };
        }
        const position = JSON.parse(localStorage["desktopPos"+index]||"null");
        await window.__TAURI__.core.invoke("desktop_widget",{index,show,position});
        localStorage[key] = show ? "1" : "0";
        button.setAttribute("aria-pressed",String(show));
        if (!restore) window.showNotice(show ? "Закреплено на рабочем столе Windows" : "Убрано с рабочего стола Windows");
      } catch (e) {
        window.showNotice("Виджет Windows · "+String(e));
      } finally {
        if (button.getAttribute("aria-pressed") !== "true") {
          observer.disconnect();
          channel?.close();
        }
        pending = false;
      }
    };
    pins.set(index,change);
    button.setAttribute("aria-pressed","false");
    button.addEventListener("click",()=>change(button.getAttribute("aria-pressed") !== "true"));
  }
  let queue=Promise.resolve();
  function sync(){
    for(const button of document.querySelectorAll("[data-pin]")){
      const index=Number(button.dataset.pin);
      if(pins.has(index)) continue;
      attach(button);
      if(pins.has(index) && localStorage["desktopPin"+index]==="1")
        queue=queue.then(()=>pins.get(index)(true,true));
    }
  }
  new MutationObserver(sync).observe(document.querySelector(".pin-list"),{childList:true});
  sync();
};
