// The page stays mounted across tab changes. Refresh on entry and after chat captures.
(() => {
  const observer = new MutationObserver(() => {
    const root = document.getElementById("memory-editor");
    if (root) { observer.disconnect(); mount(root); }
  });
  observer.observe(document.body, { childList: true, subtree: true });
  if (document.getElementById("memory-editor")) {
    observer.disconnect(); mount(document.getElementById("memory-editor"));
  }

  function mount(root) {
    const types = {
      person: ["Люди", "#b8a0ff"], fact: ["Факты", "#7ed6fa"], event: ["События", "#ffae85"],
      project: ["Проекты", "#7de2bd"], place: ["Места", "#f7d67f"],
      interest: ["Интересы", "#fd9ecc"], other: ["Другое", "#c5cfdf"]
    };
    const options = Object.entries(types).map(([v,[text]]) => `<option value="${v}">${text}</option>`).join("");
    root.innerHTML = `
      <div class="mem-bar"><h2>Память</h2><span id="mem-count"></span><div class="mem-space"></div>
        <button data-op="import">Импорт</button><button data-op="export">Экспорт</button>
        <button class="pill" data-op="settings"><i></i> Настройки</button></div>
      <p class="mem-alert" role="alert" hidden></p>
      <div class="mem-bar mem-analysis glass">
        <button class="pill" data-op="auto">Автоанализ</button>
        <small id="mem-progress" role="status"></small><div class="mem-space"></div>
        <button data-op="analyze">Разобрать чат</button>
        <button class="pill" data-op="review" hidden></button>
      </div>
      <div class="mem-bar mem-tools">
        <div class="mem-tabs"><button data-op="graph">Граф</button><button data-op="list">Список</button></div>
        <input type="search" aria-label="Поиск по памяти" placeholder="Поиск по памяти">
        <select aria-label="Категория"><option value="">Все категории</option>${options}</select>
        <button class="primary" data-op="add">＋ Запись</button></div>
      <div class="mem-body glass">
        <div class="mem-map">
          <div class="mem-canvas"></div>
          <div class="mem-zoom"><button data-op="minus" title="Отдалить">−</button><button data-op="fit" title="Вписать граф">⛶</button><button data-op="plus" title="Приблизить">＋</button><button data-op="layout" title="Сбросить позиции узлов">↺</button></div>
          <small id="mem-filter"></small>
        </div>
        <div class="mem-detail"></div>
      </div>
      <div class="mem-bar mem-foot"><button data-op="settings" id="mem-status"></button>
        <div class="mem-space"></div><button data-op="preview">Проверить поиск</button><button data-op="tidy">Проверить связи</button><button data-op="refresh">Обновить</button>
        <button data-op="backup">Предыдущая версия</button></div>
      <dialog class="mate-dialog mem-dialog" aria-labelledby="mem-title"></dialog>`;
    const $ = sel => root.querySelector(sel);
    const canvas = $(".mem-canvas"), detail = $(".mem-detail"), dialog = $("dialog");
    const search = $("input"), category = $("select");
    let state, selected, index, mode = "graph", page = 0, busy = false, camera;
    const api = (action, data) => window.__TAURI__.core.invoke("memory", { action, data, revision: state?.revision });
    const text = (parent, tag, value, cls) => {
      const el = document.createElement(tag);
      if (cls) el.className = cls;
      el.textContent = value; parent.append(el); return el;
    };
    const button = (parent, label, action, cls) => {
      const el = text(parent,"button",label,cls);
      el.type = "button"; el.onclick = action; return el;
    };
    function alert(message) {
      const el = $(".mem-alert"); el.hidden = !message; el.textContent = message || "";
    }
    async function run(task) {
      if (busy) return;
      busy = true;
      const panel = dialog.open ? dialog.querySelector("form") : root;
      panel.inert = true;
      try { await task(); }
      catch (err) {
        if (dialog.open) dialog.querySelector(".error").textContent = String(err);
        else { alert(String(err)); window.showNotice(String(err)); }
      } finally { panel.inert = false; busy = false; }
    }
    function refresh() {
      if (dialog.open || root.parentElement.hidden) return;
      run(async () => { state = await api("read"); render(); });
    }
    new MutationObserver(refresh).observe(root.parentElement,{attributes:true,attributeFilter:["hidden"]});
    new MutationObserver(() => { if (state) status(); }).observe(root,{attributes:true,attributeFilter:["data-history"]});
    window.addEventListener("memory-changed",refresh);
    // Read only the revision while the editor is visible. Leave open forms intact.
    let checking = false;
    setInterval(async () => {
      if (!state || root.parentElement.hidden || document.hidden || busy || checking || dialog.open) return;
      checking = true;
      try {
        const progress = await api("status");
        if (busy || dialog.open || root.parentElement.hidden) return;
        if (state.revision!==progress.revision) refresh();
        else if (state.status!==progress.status) {state.status=progress.status;status();}
      } catch (e) {alert(String(e));}
      finally {checking=false;}
    },2500);
    refresh();

    async function commit(change, focus = selected, reset = false) {
      const draft = structuredClone(state.data);
      change(draft);
      state = await api("save",draft);
      dialog.close();
      selected = focus;
      if (reset) { search.value = category.value = ""; camera = null; page = 0; }
      render();
    }

    // Only static strings are interpolated into markup. Memory content is always text.
    function form(title, markup, submit, handler) {
      dialog.innerHTML = `<form><h3 id="mem-title">${title}</h3>${markup}<small class="error" role="alert"></small>
        <div><button type="button" class="cancel">Отмена</button><button class="primary">${submit}</button></div></form>`;
      const f = dialog.querySelector("form");
      f.querySelector(".cancel").onclick = () => dialog.close();
      f.onsubmit = ev => { ev.preventDefault(); run(() => handler(f.elements)); };
      dialog.oncancel = ev => { if (busy) ev.preventDefault(); };
      dialog.showModal();
      return f;
    }
    function settings() {
      const s = state.data.settings;
      const f = form("Настройки памяти",`
        <label><input type="checkbox" name="enabled"> Использовать в ответах</label>
        <small>Граф общий для всех чатов этого профиля Windows. Подходящие записи и связи передаются выбранному ИИ-провайдеру. Отключение истории также отключает чтение памяти.</small>
        <label><input type="checkbox" name="capture"> Сохранять по команде «Запомни …»</label>
        <small>Напишите «Запомни, что я люблю кофе» или «Запомни: я люблю кофе». После успешного ответа клиент сохранит факт без вложений. Чтение и автоанализ настраиваются отдельно.</small>
        <label><input type="checkbox" name="semantic"> Поиск по смыслу на устройстве</label>
        <small>${state.vectors?"Navec · локальные векторы русских слов. Дополнительные запросы к ИИ не нужны.":"Модель Navec недоступна. Работает поиск по основам слов и связям."}</small>
        <label>Забывать через сколько дней<input type="number" min="0" max="3650" name="forget_days" required></label>
        <small>0 отключает забывание. Автозаписи с важностью ниже 70 перестанут попадать в ответы, если долго не подтверждаются. Они остаются в редакторе. Ручные и закреплённые записи сохраняют приоритет.</small>
        <label>Узлов на ответ · от 1 до 30<input name="limit" type="number" min="1" max="30" required></label>
        <label>Глубина поиска по связям<select name="depth">
          <option value="0">Только совпадения и закреплённые</option><option value="1">Один переход</option>
          <option value="2">Два перехода</option><option value="3">Три перехода</option></select></label>
        <label>Минимальная важность · от 0 до 100<input name="minimum" type="number" min="0" max="100" required></label>
        <small>Закреплённые записи имеют приоритет независимо от порога. Скрытые исключены всегда.</small>
        <small>Файлы на диске и экспорт не зашифрованы. Сохраняется одна предыдущая версия.</small>`,
        "Сохранить", e => commit(d => {
          Object.assign(d.settings,{enabled:e.enabled.checked,capture:e.capture.checked,depth:+e.depth.value,limit:+e.limit.value,minimum:+e.minimum.value,
            semantic:e.semantic.checked,forget_days:+e.forget_days.value});
        }));
      for (const [k,v] of Object.entries(s)) {
        const input = f.elements[k];
        if (!input) continue;
        if (input.type === "checkbox") input.checked = v; else input.value = v;
      }
    }

    function autoSettings() {
      const auto = state.data.settings.auto;
      const f = form("Автоанализ сообщений",`
        <div class="mem-auto-grid"><div><label>После ответа модели<select name="mode">
          <option value="off">Не анализировать</option><option value="review">Предлагать на проверку</option>
          <option value="auto">Сразу добавлять в граф</option>
        </select></label>
        <small>Каждое подходящее сообщение вызывает дополнительный запрос к модели чата. Это расходует токены и лимиты. Режим общий для всех подключений.</small>
        <small>Отправляются только ваши реплики, без ответов ИИ и содержимого вложений. Чтение графа настраивается отдельно.</small>
        <label><input name="links" type="checkbox"> Извлекать связи между узлами</label>
        <p>Категории для извлечения</p>
        <div class="mem-kinds">${Object.entries(types).map(([v,[label]])=>`<label><input type="checkbox" name="kinds" value="${v}"> ${label}</label>`).join("")}</div>
        <small>Для связи выберите обе категории.</small></div>
        <div><strong>Фильтры и контекст</strong>
        <div class="mem-limits">
          <label>Уверенность от, %<input type="number" min="0" max="100" required name="confidence"></label>
          <label>Фактов и связей за раз<input type="number" min="1" max="15" required name="maximum"></label>
          <label>Минимум символов<input type="number" min="1" max="500" required name="min_chars"></label>
          <label>Прошлых реплик<input type="number" min="0" max="5" required name="previous"></label>
        </div>
        <label>Ожидание второй реплики, с<input type="number" min="0" max="60" required name="batch_seconds"></label>
        <small>0 — анализ сразу. При включённой истории две соседние реплики одного чата можно разобрать за один запрос. Лимит записей применяется ко всей паре.</small>
        <small>Уверенность оценивает сама модель. Она может ошибаться. За раз можно извлечь от 1 до 15 фактов и связей.</small>
        <small>Порог длины от 1 до 500 символов позволяет пропустить короткие сообщения. Для контекста можно включить до 5 прошлых реплик при включённой истории. При 0 отправляется только новое сообщение.</small>
        <small>При ручном разборе чата действуют категории, порог уверенности и лимит записей.</small></div></div>`,
        "Сохранить",e=>commit(d=>{
          const kinds=Array.from(e.kinds).filter(k=>k.checked).map(k=>k.value);
          if (!kinds.length) throw Error("Выберите хотя бы одну категорию");
          d.settings.auto={mode:e.mode.value,confidence:+e.confidence.value,maximum:+e.maximum.value,
            previous:+e.previous.value,min_chars:+e.min_chars.value,links:e.links.checked,kinds,batch_seconds:+e.batch_seconds.value};
        }));
      dialog.scrollTop=0;
      const e=f.elements;
      for (const k of ["mode","confidence","maximum","previous","min_chars","batch_seconds"]) e[k].value=auto[k];
      e.links.checked=auto.links;
      for (const kind of e.kinds) kind.checked=auto.kinds.includes(kind.value);
    }

    function analyzeChat() {
      const id=Number(root.dataset.chat);
      if (!id) return window.showNotice("Сначала откройте сохранённый диалог");
      if (root.dataset.history==="false") return window.showNotice("Разрешите использование истории в настройках ИИ");
      const f=form("Разобрать текущий чат",`
        <p class="mem-provider"></p>
        <label>Последних сообщений пользователя<input type="number" min="1" max="12" value="5" name="count" required></label>
        <small>Один дополнительный запрос. Берутся только ваши реплики с конца диалога в текущем подключении, до 4000 символов каждая. Вложения и ответы модели исключены.</small>
        <small>Результат всегда попадёт на проверку. Автоанализ новых сообщений не включится.</small>`,
        "Разобрать",async e=>{
          if (root.dataset.provider!==provider || Number(root.dataset.chat)!==id) throw Error("Диалог изменился. Откройте окно заново.");
          state.status=await window.__TAURI__.core.invoke("analyze_chat",{id,count:+e.count.value});
          dialog.close();status();
        });
      const provider=root.dataset.provider;
      f.querySelector(".mem-provider").textContent="Подключение · "+provider;
    }

    function review() {
      const f=form("Предложения памяти",`
        <small>Отметьте факты и связи, которые хотите добавить. Остальные предложения будут отклонены. Внизу каждой карточки приведена цитата из вашего сообщения.</small>
        <div class="mem-review"></div>`,
        "Применить",async ()=>{
          const approved=Array.from(f.querySelectorAll("input:checked"),el=>+el.value);
          state=await api("review",approved);
          dialog.close();search.value=category.value="";camera=null;render();
        });
      const box=f.querySelector(".mem-review");
      state.data.pending.forEach((v,i)=>{
        const label=text(box,"label","");
        const check=document.createElement("input");
        check.type="checkbox";check.value=i;label.append(check);
        text(label,"strong",v.relation?`${v.name} → ${v.relation} → ${v.target}`:v.name);
        const kind=types[v.kind][0]+(v.relation?" → "+types[v.target_kind][0]:"");
        text(label,"small",`${kind} · Уверенность ${v.confidence}% · Важность ${v.importance}`);
        if(v.topics) text(label,"small","Темы поиска · "+v.topics);
        text(label,"small","«"+v.quote+"»");
      });
      const update=()=>{
        const count=f.querySelectorAll("input:checked").length;
        f.querySelector(".primary").textContent=count?"Добавить · "+count:"Отклонить все";
      };
      box.onchange=update;update();
    }

    function edit(n) {
      const id = n?.id || crypto.randomUUID();
      const f = form(n ? "Изменить запись" : "Новая запись",`
        <label>Название<input name="title" maxlength="120" required pattern=".*\\S.*" autofocus placeholder="Например, Саша"></label>
        <label>Категория<select name="kind">${options}</select></label>
        <label>Описание<textarea name="note" rows="3" maxlength="3000"></textarea></label>
        <label>Другие имена или ключевые слова<input name="aliases" maxlength="300" placeholder="Александр, Саня"></label>
        <label>Темы для поиска<input name="topics" maxlength="250"></label>
        <small>После ручного сохранения запись не забывается автоматически.</small>
        <label>Важность · <output></output><input type="range" min="0" max="100" name="importance"></label>
        <label><input type="checkbox" name="pinned"> Закрепить для ответов</label>
        <label><input type="checkbox" name="muted"> Скрыть от модели</label>`,
        "Сохранить", e => commit(d => {
          const item = {id, name:e.title.value.trim(), kind:e.kind.value, note:e.note.value.trim(),aliases:e.aliases.value.trim(),topics:e.topics.value.trim(),confirmed:0,
            importance:+e.importance.value,pinned:e.pinned.checked,muted:e.muted.checked,position:n?.position || null};
          if (n) d.nodes[d.nodes.findIndex(v=>v.id===id)] = item; else d.nodes.push(item);
        },id,true));
      const e = f.elements;
      e.title.value = n?.name || ""; e.kind.value = n?.kind || "fact";
      e.note.value = n?.note || ""; e.aliases.value = n?.aliases || "";
      e.topics.value=n?.topics || "";
      e.importance.value = n?.importance ?? 50;
      e.importance.oninput = () => f.querySelector("output").value = e.importance.value;
      e.importance.oninput();
      e.pinned.checked = !!n?.pinned; e.muted.checked = !!n?.muted;
      e.title.focus();
    }

    function link(edge) {
      const f = form(edge ? "Изменить связь" : "Новая связь",`
        <label>Откуда<select name="from"></select></label>
        <label>Связь<input name="label" placeholder="Например, дружит с" required maxlength="80" pattern=".*\\S.*"></label>
        <label>Куда<select name="to"></select></label>
        <label><input type="checkbox" name="archived"> Архивная связь</label>
        <small>Архив не используется для ответов. Ручные связи защищены от автоматической замены.</small>`,"Сохранить",e=>commit(d=>{
          const item = {id:edge?.id || crypto.randomUUID(),from:e.from.value,to:e.to.value,label:e.label.value.trim(),
            ended:e.archived.checked?(edge?.ended || Math.floor(Date.now()/1000)):0,automatic:false};
          if (edge) d.links[d.links.findIndex(v=>v.id===edge.id)] = item; else d.links.push(item);
        },e.from.value,true));
      const e = f.elements;
      for (const n of index.values()) {
        const label = n.name+" · "+types[n.kind][0]+" · "+n.id.slice(0,5);
        for (const input of [e.from,e.to]) input.add(new Option(label,n.id));
      }
      e.from.value = edge?.from || selected;
      e.to.value = edge?.to || state.data.nodes.find(n=>n.id!==selected).id;
      e.label.value = edge?.label || "";
      e.archived.checked=!!edge?.ended;
      if (edge) button(f.querySelector("div"),"Удалить",()=>remove(edge,true),"mem-red").classList.add("mem-first");
    }
    function remove(item,isLink=false) {
      const count = state.data.links.filter(l=>l.from===item.id || l.to===item.id).length;
      const f = form(isLink?"Удалить связь?":"Удалить запись?","<p></p>","Удалить",()=>commit(d=>{
        if (!isLink) d.nodes = d.nodes.filter(v=>v.id!==item.id);
        d.links = d.links.filter(v=>isLink?v.id!==item.id:v.from!==item.id && v.to!==item.id);
      },isLink?selected:null,true));
      f.querySelector("p").textContent = isLink?item.label:`Из графа исчезнет запись «${item.name}». Количество удаляемых связей — ${count}.`;
      f.querySelector(".primary").className = "danger";
    }

    async function transfer(action) {
      const incoming = await api(action);
      if (!incoming) return;
      if (action==="export") {window.showNotice("Память экспортирована"); return;}
      const restore = action==="backup";
      const graph = state.data;
      const ids = new Set(graph.nodes.map(n=>n.id));
      const newNodes = incoming.nodes.filter(n=>!ids.has(n.id));
      const linkIds = new Set(graph.links.map(l=>l.id));
      const key = l=>JSON.stringify([l.from,l.to,l.label.trim().toLowerCase(),l.ended||0]);
      const pairs = new Set(graph.links.map(key));
      const newLinks = incoming.links.filter(l=>!linkIds.has(l.id) && !pairs.has(key(l)));
      const f = form(restore?"Предыдущая версия":"Импорт памяти",`
        <p>В файле узлов — ${incoming.nodes.length}, связей — ${incoming.links.length}.</p>
        <small class="mem-preview"></small>
        ${restore?"":`<label><input type="radio" name="strategy" value="merge" checked> Объединить</label>
        <small>Добавится узлов — ${newNodes.length}, связей — ${newLinks.length}. При совпадении ID сохраняется местная версия.</small>`}
        <label><input type="radio" name="strategy" value="replace" ${restore?"checked":""}> Заменить весь граф</label>
        <small>Текущая версия останется в резервной копии до следующего сохранения. История чатов сохранится.</small>
        <label><input type="checkbox" name="prefs"> Перенести параметры поиска</label>
        <small>Чтение, запись и автоанализ отключатся. При замене очистятся предложения на проверке.</small>`,
        restore?"Восстановить":"Импортировать",e=>commit(d=>{
          if (e.strategy.value==="replace") {d.nodes=incoming.nodes;d.links=incoming.links;d.pending=[];}
          else {d.nodes.push(...newNodes);d.links.push(...newLinks);}
          if (e.prefs.checked) for(const k of ["depth","minimum","limit","semantic","forget_days"]) d.settings[k]=incoming.settings[k];
          d.settings.auto.mode="off";
          d.settings.enabled=d.settings.capture=false;
        },null,true));
      f.querySelector(".mem-preview").textContent = incoming.nodes.slice(0,4).map(n=>n.name).join(" · ");
    }

    async function tidy() {
      const draft=await api("tidy");
      const old=new Map(state.data.links.map(l=>[l.id,l]));
      const changes=draft.links.filter(l=>l.ended && !old.get(l.id)?.ended);
      if (!changes.length) return window.showNotice("Повторяющихся или конфликтующих связей не найдено");
      const f=form("Проверить связи",`
        <small>Отметьте связи для переноса в архив. Предложены повторы и более ранние связи с разными значениями одного свойства. Порядок добавления может отличаться от порядка событий.</small>
        <div class="mem-review"></div>`,"В архив",()=>commit(d=>{
          const ids=new Set(Array.from(f.querySelectorAll("input:checked"),v=>v.value));
          if (!ids.size) throw Error("Выберите связи для архива");
          for (const l of d.links) if(ids.has(l.id)) l.ended=Math.floor(Date.now()/1000);
        }));
      for (const l of changes) {
        const label=text(f.querySelector(".mem-review"),"label","");
        const check=document.createElement("input");check.type="checkbox";check.value=l.id;label.append(check);
        text(label,"strong",index.get(l.from).name+" → "+l.label+" → "+index.get(l.to).name);
      }
    }
    function choose(id) { selected = id; render(); }
    function status() {
      const s = state.data.settings;
      const mode={off:"выкл.",review:"проверка",auto:"автозапись"}[s.auto.mode];
      $('[data-op="auto"]').textContent="Автоанализ · "+mode;
      $('[data-op="auto"]').classList.toggle("mem-on",s.auto.mode!=="off");
      const pending=state.data.pending.length;
      const reviewButton=$('[data-op="review"]');
      reviewButton.hidden=!pending;reviewButton.textContent="Проверить · "+pending;
      $("#mem-progress").textContent=state.status || "";
      const enabled = s.enabled && root.dataset.history !== "false";
      $("#mem-status").textContent = (enabled?"● Чтение вкл.":s.enabled?"История выкл.":"Чтение выкл.") +
        (s.capture?" · «Запомни» вкл.":" · «Запомни» выкл.");
    }
    function render() {
      const {nodes,settings} = state.data;
      const links=state.data.links.filter(l=>!l.ended);
      const expired=n=>n.confirmed>0 && !n.pinned && n.importance<70 && settings.forget_days>0 && Date.now()/1000-n.confirmed>=settings.forget_days*86400;
      alert(state.recovered?"Открыта резервная копия. Чтение и запись из чата отключены. Сохраните изменения для восстановления файла.":"");
      index = new Map(nodes.map(n=>[n.id,n]));
      const q = search.value.toLowerCase().trim();
      const visible = nodes.filter(n=>(!category.value || n.kind===category.value) &&
        [n.name,n.note,n.aliases,n.topics||""].some(v=>v.toLowerCase().includes(q)));
      if (!visible.some(n=>n.id===selected)) selected = visible[0]?.id;
      const n = index.get(selected);
      $("#mem-count").textContent = `Узлы · ${nodes.length}    Связи · ${links.length}`;
      status();
      for (const b of root.querySelectorAll(".mem-tabs button")) b.classList.toggle("active",b.dataset.op===mode);
      detail.replaceChildren();canvas.replaceChildren();
      detail.hidden = !n;
      $(".mem-zoom").hidden = !n || mode==="list";
      $("#mem-filter").textContent = "";
      if (!n) {
        const empty = text(canvas,"div","","mem-empty");
        text(empty,"h3",nodes.length?"Совпадений нет":"Что стоит запомнить?");
        text(empty,"p",nodes.length?"Попробуйте другой запрос или категорию.":"Добавьте людей, интересы и события, а затем свяжите их между собой.");
        if (nodes.length) button(empty,"Сбросить фильтры",()=>{search.value=category.value="";filter();},"pill");
        else button(empty,"Создать первую запись",()=>edit(),"primary");
        return;
      }
      const top = text(detail,"div","","mem-bar");
      text(top,"strong",types[n.kind][0]).style.color = types[n.kind][1];
      text(top,"small","Важность · "+n.importance);
      text(detail,"h3",n.name);
      if (n.aliases) text(detail,"small",n.aliases);
      if (n.topics) text(detail,"small","Темы · "+n.topics);
      if (n.confirmed) text(detail,"small",(expired(n)?"Забыто · ":"Подтверждено · ")+new Date(n.confirmed*1000).toLocaleDateString("ru-RU"));
      if (n.note) text(detail,"p",n.note);
      if (n.muted || n.pinned) text(detail,"small",n.muted?"Скрыто от модели":"Закреплено");
      const actions = text(detail,"div","","mem-bar");
      button(actions,"Изменить",()=>edit(n),"pill");
      button(actions,"Удалить",()=>remove(n),"mem-red");
      const related = state.data.links.filter(l=>l.from===selected || l.to===selected);
      const heading = text(detail,"div","","mem-bar");
      text(heading,"strong","Связи · "+related.length);
      button(heading,"＋ Связь",()=>link(),"pill").disabled = nodes.length<2;
      if (nodes.length<2) text(detail,"small","Добавьте вторую запись, чтобы создать связь.");
      for (const l of related) {
        const out = l.from===selected, other = index.get(out?l.to:l.from);
        const row = text(detail,"div","","mem-link");
        button(row,(l.ended?"Архив · ":"")+(out?"→ ":"← ")+l.label+" · "+other.name,()=>{
          search.value=category.value="";camera=null;choose(other.id);
        });
        button(row,"✎",()=>link(l)).title = "Изменить связь";
      }
      if (mode==="list") {
        const list = text(canvas,"div","","mem-list");
        page = Math.min(page,Math.floor((visible.length-1)/50));
        if (visible.length>50) {
          const bar=text(list,"div","","mem-bar");
          button(bar,"‹",()=>{page--;render();}).disabled=page===0;
          text(bar,"small",`${page+1} / ${Math.ceil(visible.length/50)}`);
          button(bar,"›",()=>{page++;render();}).disabled=(page+1)*50>=visible.length;
        }
        for (const item of visible.slice(page*50,page*50+50)){
          const b = button(list,"",()=>{const y=list.scrollTop;choose(item.id);$(".mem-list").scrollTop=y;},item===n?"active":"");
          text(b,"strong",item.name);
          text(b,"small",types[item.kind][0]+(item.muted?" · скрыто":item.pinned?" · закреплено":expired(item)?" · забыто":"")).style.color=types[item.kind][1];
        }
      } else draw(visible,links);
    }
    function filter() {camera=null;page=0;render();}
    search.oninput=category.onchange=()=>{if(state)filter();};
    for (const b of root.querySelectorAll("[data-op]")) b.onclick = () => {
      const op = b.dataset.op;
      if (op==="refresh") return refresh();
      if (!state) return;
      if (op==="settings") settings();
      else if (op==="auto") autoSettings();
      else if (op==="analyze") analyzeChat();
      else if (op==="review") review();
      else if (op==="tidy") run(tidy);
      else if (op==="preview") {
        const f = form("Проверить поиск",`
          <label>Сообщение<input name="query" placeholder="Например, кто такой Саша?" maxlength="1000" autofocus required></label>
          <small>Здесь можно проверить подбор записей, даже когда память отключена. Запрос останется на устройстве.</small>
          <pre hidden></pre>`,"Проверить",async e=>{
            const result = await api("preview",e.query.value);
            const pre = f.querySelector("pre");
            pre.hidden=false;
            pre.textContent=result || "Подходящих записей нет.";
          });
        f.querySelector(".cancel").textContent="Закрыть";
      }
      else if (op==="add") edit();
      else if (["import","backup","export"].includes(op)) run(()=>transfer(op));
      else if (["list","graph"].includes(op)) {mode=op;filter();}
      else if (op==="fit") filter();
      else if (op==="layout") form("Сбросить расположение?", "<p>Все узлы будут расставлены заново. Записи и связи сохранятся.</p>", "Сбросить",
        ()=>commit(d=>{for(const n of d.nodes)n.position=null;},selected,true));
      else zoom(op==="plus"?1.25:0.8);
    };

    function updateView() {
      const {x,y,w,h} = camera;
      $(".mem-canvas svg").setAttribute("viewBox",[x,y,w,h].join(" "));
    }
    function zoom(factor,center) {
      const c = camera;
      if (!c || c.w/factor<120 || c.w/factor>500000) return;
      const anchor = center || {x:c.x+c.w/2,y:c.y+c.h/2};
      c.x = anchor.x+(c.x-anchor.x)/factor; c.y = anchor.y+(c.y-anchor.y)/factor;
      c.w/=factor;c.h/=factor;updateView();
    }
    function draw(visible,links) {
      // Cap the SVG; search and the paginated list still cover the whole graph.
      const shown = visible.slice(0,100);
      if (!shown.some(n=>n.id===selected)) shown[shown.length-1]=index.get(selected);
      if (visible.length>100) $("#mem-filter").textContent = "100 из "+visible.length+" · Уточните поиск";
      const positions=new Map(),edges=[];
      const svgEl=(parent,tag,attrs={})=>{
        const el=document.createElementNS("http://www.w3.org/2000/svg",tag);
        for (const [k,v] of Object.entries(attrs)) el.setAttribute(k,v);
        parent.append(el);return el;
      };
      const svg=svgEl(canvas,"svg",{"aria-label":"Граф памяти"});
      const marker=svgEl(svgEl(svg,"defs"),"marker",{id:"mem-arrow",markerWidth:7,markerHeight:7,refX:6,refY:3.5,orient:"auto"});
      svgEl(marker,"path",{d:"M0 0 L7 3.5 L0 7Z",fill:"#aab6d3"});
      shown.forEach((n,i)=>{
        const ring=Math.ceil((Math.sqrt(1+4*i/3)-1)/2);
        const angle=(i-1-3*ring*(ring-1))*Math.PI/(3*ring||1);
        const [x,y]=n.position || [Math.cos(angle)*ring*205,Math.sin(angle)*ring*146];
        positions.set(n.id,{x,y,r:15+n.importance/10});
      });
      if (!camera) {
        const xs=Array.from(positions.values(),p=>p.x),ys=Array.from(positions.values(),p=>p.y);
        const x=Math.min(...xs)-110,y=Math.min(...ys)-85;
        const w=Math.max(...xs)+110-x,h=Math.max(...ys)+105-y;
        camera={x:x+Math.min(0,(w-520)/2),y:y+Math.min(0,(h-350)/2),w:Math.max(w,520),h:Math.max(h,350)};
      }
      updateView();
      const cut=(s,n)=>Array.from(s).length<=n?s:Array.from(s).slice(0,n).join("")+"…";
      const parallel=new Map();
      for (const l of links) {
        const a=positions.get(l.from),b=positions.get(l.to);
        if (!a || !b) continue;
        if(edges.length>=300){$("#mem-filter").textContent="Показаны первые 300 связей";break;}
        const key=[l.from,l.to].sort().join();
        const offset=parallel.get(key)||0;parallel.set(key,offset+1);
        const g=svgEl(svg,"g",{class:"mem-edge"});
        svgEl(g,"title").textContent=l.label;
        const path=svgEl(g,"path",{"marker-end":"url(#mem-arrow)"});
        const label=svgEl(g,"text");
        label.textContent=cut(l.label,16);
        g.onclick=()=>link(l);
        edges.push(()=>{
          const dx=b.x-a.x,dy=b.y-a.y,len=Math.hypot(dx,dy)||1;
          const bend=Math.ceil(offset/2)*(offset%2?1:-1)*46*(l.from<l.to?1:-1);
          const cx=(a.x+b.x)/2-bend*dy/len,cy=(a.y+b.y)/2+bend*dx/len;
          const end=Math.hypot(cx-b.x,cy-b.y)||1;
          path.setAttribute("d",`M${a.x},${a.y} Q${cx},${cy} ${b.x+(cx-b.x)*(b.r+5)/end},${b.y+(cy-b.y)*(b.r+5)/end}`);
          label.setAttribute("x",(a.x+b.x+2*cx)/4); label.setAttribute("y",(a.y+b.y+2*cy)/4-6);
        });
      }
      for (const n of shown) {
        const p=positions.get(n.id);
        const group=p.group=svgEl(svg,"g",{"data-id":n.id,tabindex:0,role:"button","aria-label":n.name,opacity:n.muted?.55:1});
        svgEl(group,"title").textContent=n.name;
        const color=types[n.kind][1];
        svgEl(group,"circle",{r:p.r+5,stroke:n.id===selected?color:"transparent",fill:color,"fill-opacity":0.16,"stroke-width":2});
        svgEl(group,"circle",{r:p.r,fill:color});
        if(n.pinned) svgEl(group,"text",{y:5,fill:"#1e2630"}).textContent="★";
        svgEl(group,"text",{y:p.r+24,class:"mem-label"}).textContent=cut(n.name,19);
        group.onkeydown=e=>{if(e.key==="Enter")choose(n.id);};
      }
      function paint(){
        for(const p of positions.values()) p.group.setAttribute("transform",`translate(${p.x} ${p.y})`);
        edges.forEach(update=>update());
      }
      paint();
      const point=e=>new DOMPoint(e.clientX,e.clientY).matrixTransform(svg.getScreenCTM().inverse());
      svg.onwheel=e=>{e.preventDefault();e.stopPropagation();zoom(e.deltaY<0?1.12:1/1.12,point(e));};
      let drag;
      svg.onpointerdown=e=>{
        if(e.button!==0 || e.target.closest(".mem-edge"))return;
        const id=e.target.closest("[data-id]")?.dataset.id;
        drag={id,start:point(e),original:{...(positions.get(id)||camera)},moved:false,scale:svg.getScreenCTM().a};
        svg.setPointerCapture(e.pointerId);
      };
      svg.onpointermove=e=>{
        if(!drag)return;
        const {id,start,original,scale}=drag;
        const target=positions.get(id)||camera;
        const at=point(e);
        const dx=at.x-start.x,dy=at.y-start.y;
        if (!drag.moved && Math.hypot(dx,dy)*scale<4)return;
        drag.moved=true;
        if(id){target.x=original.x+dx;target.y=original.y+dy;paint();}
        else {camera.x-=dx;camera.y-=dy;updateView();}
      };
      svg.onpointercancel=()=>{drag=null;render();};
      svg.onpointerup=()=>{
        if(!drag)return;
        const {id,moved}=drag;drag=null;
        if(!id)return;
        if(!moved)return choose(id);
        const p=positions.get(id);
        run(()=>commit(d=>{d.nodes.find(n=>n.id===id).position=[p.x,p.y];},id));
      };
    }
  }
})();
