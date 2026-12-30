// Run from the repository root after Trunk, with playwright-core and Edge available.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const { chromium } = require("playwright-core");

function fixtures(source) {
  const rates={USD:"1", RUB:"82", EUR:"0.92", BTC:"0.00002"};
  const empty={chats:[],id:0,previews:[],turns:[],draft:""};
  let chats=[[7,"Старый чат",Date.now()-540000,6],[8,"Черновик",Date.now(),0]];
  let prefs={name:"Альма",instruction:"Тест",general:{}};
  let active={name:"Local",url:"http://127.0.0.1:1234/v1",model:"google/gemma-4-e4b",effort:"",codex:false,remember:false};
  const profiles=[active,{...active,name:"Codex",url:"",codex:true,model:"gpt-test"}];
  window.__TAURI__={core:{Channel:class {},invoke:async(cmd,{input,deltas}={})=>{
    if(cmd==="chrome"){
      if(["drag","size"].includes(input.op)) (window.windowActions??=[]).push(input.op);
      return;
    }
    if(cmd==="updates"){
      (window.updateActions??=[]).push(input.op);
      return ["0.1.4",false,window.updatePhase||"IDLE"];
    }
    if(cmd==="models")return input.config.codex
      ? [["gpt-test",["low","medium","high","xhigh","max"]],["gpt-other",["none","low","medium"]]]
      : [[input.config.model,[]]];
    if(cmd==="apply"){
      active=input.config;
      profiles[profiles.findIndex(p=>p.name===active.name)]=active;
    }
    if(cmd==="settings"||cmd==="apply")return {profiles,active};
    if(cmd==="open_chat"||input?.op==="chat_approval"){
      const saved=JSON.parse(localStorage.testApprovals||"{}");
      const id=input.id|| (cmd==="open_chat" ? 0 : 9);
      if(input.op==="chat_approval"){
        saved[id]={approval_mode:input.approval_mode,draft:saved[id]?.draft??input.text};
        localStorage.testApprovals=JSON.stringify(saved);
        if(input.id)return null;
      }
      const list=saved[9]?[[9,"Новый диалог",Date.now(),0],...chats]:chats;
      return {...empty,id,chats:list,...saved[id]};
    }
    if(cmd==="tool_decision"){
      window.decision(input);
      return;
    }
    if(cmd==="send_message" && input.text==="Проверка инструментов"){
      window.approvalMode=input.approval_mode;
      const action={id:"confirm",title:"Таймер",detail:"Запустить на 60 сек.",status:"ask",sources:[]};
      deltas.onmessage({result:"activity",text:JSON.stringify(action)});
      window.approved=await new Promise(resolve=>window.decision=resolve);
      deltas.onmessage({result:"schedule",text:JSON.stringify(["confirm",Math.floor(Date.now()/1000)+60,null])});
      window.scheduled=await new Promise(resolve=>window.decision=resolve);
      for (const cmd of [
        {kind:"notes",index:null,before:null,value:"Звонок",at:0},
        {kind:"tasks",index:null,before:null,value:"Тест",at:0},
        {kind:"tasks",index:0,before:"○ Тест",value:"done",at:0},
        {kind:"events",index:null,before:null,value:"2029-01-02 Проверка",at:0},
        {kind:"notes",index:0,before:"Звонок",value:null,at:0}
      ]) {
        deltas.onmessage({result:"schedule",text:JSON.stringify(["change",cmd])});
        const receipt=await new Promise(resolve=>window.decision=resolve);
        if(receipt.op!=="allow") throw Error("Widget command failed: "+cmd.kind);
      }
      action.status="done";
      action.elapsed_ms=125; action.key="timer";action.outcome="Сохранено в виджете";
      deltas.onmessage({result:"activity",text:JSON.stringify(action)});
      return {...empty,id:1,turns:[[input.text,"[Источник](https://example.org) [Нельзя](javascript:alert) ![Фото](https://example.org/photo.gif) ![Нет](file:///private)"]],actions:[[action]]};
    }
    if(cmd==="send_message"){
      deltas.onmessage({result:"reasoning",text:"Проверка "});
      deltas.onmessage({result:"reasoning",text:"данных"});
      await new Promise(resolve=>window.continueChat=resolve);
      deltas.onmessage({result:"delta",text:"Первая"});
      await new Promise(resolve=>window.continueChat=resolve);
      deltas.onmessage({result:"delta",text:" часть"});
      await new Promise(resolve=>window.continueChat=resolve);
      return {...empty,id:7,chats,turns:[["Старый чат","Архив"],["Обычный режим","Тест"],[input.text,"Первая часть"]],
        models:["gpt-test","gpt-test","google/gemma-4-e4b"],
        usage:[{tokens:542},{},{tokens:70,input_tokens:21948,cached_tokens:20224,context_tokens:11190,model_requests:2}],
        generated:[[],[],["data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="]],
        reasoning:[{text:"",summary:true,ms:null},{text:"Краткий план",summary:true,ms:600},
          {text:"Проверка данных",summary:false,ms:1720}]};
    }
    if(cmd==="background")return [];
    switch(input?.op){
      case "voice_installed":return true;
      case "voice_list":return ["mita.json","sleepy_mita.json","Луна.2.JSON"];
      case "system":return window.sample||{cpu:17,ram:82,gpu:21,temp:64};
      case "rename":
        return chats=chats.map(([id,name,...meta])=>[id,id===input.id?input.text:name,...meta]);
      case "delete":
        return chats=chats.filter(([id])=>id!==input.id);
      case "prefs":
        if(input.prefs){
          if(!input.prefs.name)throw "Укажите имя";
          prefs=input.prefs;
        }
        return prefs;
      case "desk":
        if(input.board) {
          localStorage.board=JSON.stringify(input.board);
          return true;
        }
        return JSON.parse(localStorage.board||'{"lists":["Работа"]}');
      case "widget_files": return {"ss14.js":source,...JSON.parse(localStorage.cards||"{}")};
      case "save_card":{
        const cards=JSON.parse(localStorage.cards||"{}");
        cards["custom/"+input.arg+".json"]=input.text;
        localStorage.cards=JSON.stringify(cards);
        return true;
      }
      case "ss14": return [{address:"ss14://test",statusData:{
        players:42,soft_max_players:80,name:"Test Station",map:"Atlas",round_id:114,preset:"Secret"
      }}];
      case "cities":return input.text==="Моск"?[{id:524901,name:"Москва",country:"Россия"}]:[];
      case "rates":return rates;
      case "chart":{
        const value=rates[input.arg]/rates[input.text];
        return Array.from({length:90},(_,j)=>[(Math.floor(Date.now()/86400000)-89+j)*86400,value*(1+j/10000)]);
      }
      case "weather":{
        const current={time:"2026-12-27T09:00",temperature_2m:8,apparent_temperature:5,
          wind_speed_10m:18,relative_humidity_2m:41,weather_code:63,is_day:1,precipitation:0};
        const hourly={...Object.fromEntries(Object.entries(current).map(([k,v])=>[k,Array(8).fill(v)])),
          weather_code:[63,73,95,0,45,2,65,86]};
        return {hourly,current,daily:{},city:input.id===524901?"Москва":"Амстердам"};
      }
      case "local_services":case "notices":return [];
      default:return {};
    }
  }}};
}

(async()=>{
  const browser=await chromium.launch({channel:"msedge",headless:true});
  try {
    const context=await browser.newContext({viewport:{width:1152,height:752},reducedMotion:"no-preference"});
    const page=await context.newPage();
    const errors=[];
    page.on("pageerror",error=>{console.error(error.message);errors.push(error.message)});
    page.setDefaultTimeout(15000);
    await context.route("http://localhost/**",route=>{
      const file="desktop/ui/dist/"+(new URL(route.request().url()).pathname.slice(1)||"index.html");
      return fs.existsSync(file)?route.fulfill({path:file}):route.abort();
    });
    await page.addInitScript(fixtures,fs.readFileSync("desktop/widgets/ss14.js","utf8"));
    const tile=i=>page.locator(`.tile[data-widget="${i}"]`);
    const open=()=>page.locator("nav button").filter({hasText:"Рабочий стол"}).first().click();
    const close=()=>page.locator('.dialog [title="Закрыть"]').first().click();
    const catalog=async name=>{
      await page.locator("#widgets-toggle").click();
      await page.locator(".pin-tabs button").last().click();
      await page.locator(".pin-list:visible button:visible").filter({hasText:name}).click();
    };
    let resume;
    const loading=new Promise(resolve=>resume=resolve);
    await page.route("**/*.wasm",async route=>{await loading;await route.fallback()});
    await page.goto("http://localhost/",{waitUntil:"commit"});
    await page.waitForFunction(()=>window.showNotice!==undefined);
    // Edge tests the region map and the JS fallback. WebView2 handles native moves.
    const region=selector=>page.locator(selector).first().evaluate(el=>getComputedStyle(el).getPropertyValue("app-region"));
    assert.equal(await region("body"),"drag");
    await page.mouse.click(100,50);
    assert.deepEqual(await page.evaluate(()=>window.windowActions),["drag"]);
    resume();
    await page.locator(".dragbar").waitFor();
    assert.equal(await region(".dragbar"),"drag");
    assert.equal(await region("header nav"),"no-drag");
    assert.equal(await region(".chat .composer"),"no-drag");
    await page.mouse.dblclick(100,50);
    await page.locator('.rail [title="История"]').click();
    assert.match(await page.locator(".drawer").evaluate(el=>getComputedStyle(el).transitionProperty),/translate/);
    assert.equal(await region(".drawer .list"),"no-drag");
    assert.equal(await region(".drawer button"),"no-drag");
    await page.locator(".compose-line textarea").click();
    assert.deepEqual(await page.evaluate(()=>window.windowActions),["drag","drag","size"]);
    for (const width of [1152,1366,660]) {
      await page.setViewportSize({width,height:752});
      await page.locator(".compose-line textarea").click();
      assert.ok(await page.locator(".drawer").isVisible());
      const box=await page.locator(".drawer").boundingBox();
      const input=await page.locator(".composer").boundingBox();
      assert.ok(box.x+box.width<=input.x && input.x+input.width<=width);
    }
    await page.setViewportSize({width:1152,height:752});
    await page.reload();
    await page.locator(".drawer.expanded").waitFor();
    await page.locator('.drawer [title="Скрыть историю"]').click();
    await page.reload();
    await page.locator('.rail [title="История"]').waitFor();
    const permission=page.locator(".tool-picker > summary");
    const modes=page.locator(".tool-mode");
    await page.locator(".compose-line textarea").fill("Текст до первого сообщения");
    assert.equal(await permission.textContent(),"Запрашивать разрешение");
    await permission.click();
    assert.equal(await page.locator(".tool-quick strong").innerText(),"Как подтверждать действия AI Mate?");
    assert.equal(await modes.count(),3);
    await modes.nth(1).click();
    assert.equal(await permission.textContent(),"Подтверждать за меня");
    await permission.click();
    await modes.last().click();
    await page.locator(".mate-dialog button").first().click();
    assert.equal(await permission.textContent(),"Подтверждать за меня");
    await permission.click();
    await modes.last().click();
    await page.locator(".mate-dialog .primary").click();
    await page.locator(".tool-picker > summary.full").waitFor();
    assert.equal(await permission.textContent(),"Полный доступ");
    await permission.click();
    assert.equal(await modes.last().getAttribute("aria-pressed"),"true");
    await page.keyboard.press("Escape");
    await page.reload();
    await permission.filter({hasText:"Полный доступ"}).waitFor();
    assert.equal(await page.locator(".compose-line textarea").inputValue(),"Текст до первого сообщения");
    await page.locator('.chat .rail [title="История"]').click();
    await page.locator(".drawer .chat-row").filter({hasText:"Старый чат"}).locator("button").first().click();
    await permission.filter({hasText:"Запрашивать разрешение"}).waitFor();
    await permission.click();
    await modes.nth(1).click();
    await permission.filter({hasText:"Подтверждать за меня"}).waitFor();
    await page.reload();
    await permission.filter({hasText:"Подтверждать за меня"}).waitFor();
    await page.locator(".drawer .chat-row").filter({hasText:"Новый диалог"}).locator("button").first().click();
    await permission.filter({hasText:"Полный доступ"}).waitFor();
    await page.locator('.drawer [title="Скрыть историю"]').click();
    await page.locator(".chat .rail [title='Новый чат']").click();
    await permission.filter({hasText:"Запрашивать разрешение"}).waitFor();
    await permission.click();
    await page.locator(".tool-quick > .row button").click();
    await page.locator(".tool-settings-link").click();
    await page.locator("#assistant-tools").waitFor();
    assert.equal(await page.locator(".tool-rule").count(),36);
    const filter=page.locator(".tool-filter input");
    await filter.fill("снимок");
    assert.equal(await page.locator(".tool-rule:visible").count(),1);
    assert.equal(await page.locator(".tool-rule:visible option").count(),2);
    await filter.fill("калькулятор");
    await page.getByLabel("Калькулятор",{exact:true}).selectOption("ask");
    await page.locator("#save-preferences").click();
    await page.locator("#save-preferences").waitFor({state:"hidden"});
    assert.equal(await page.getByLabel("Калькулятор",{exact:true}).inputValue(),"ask");
    await page.locator('nav [title="Главная"]').click();
    await page.locator(".compose-line textarea").fill("Проверка инструментов");
    await page.locator(".send").click();
    await page.locator(".tool-approval .primary").click();
    assert.equal(await page.evaluate(()=>window.approvalMode),"request");
    await page.locator(".reply .tool-log > summary").click();
    assert.match(await page.locator(".reply .tool-log").innerText(),/Готово/);
    await page.locator(".reply .tool-entry > summary").first().click();
    assert.ok(await page.locator(".reply .tool-report").first().isVisible());
    assert.equal(await page.locator(".reply a").count(),1);
    const photo=page.locator(".reply img");
    assert.equal(await photo.count(),1);
    assert.equal(await photo.getAttribute("src"),null);
    await page.route("https://example.org/photo.gif",route=>route.fulfill({
      contentType:"image/gif",body:Buffer.from("R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw==","base64")
    }));
    await photo.click();
    await page.locator(".reply img:not([data-photo])").click();
    await page.locator(".file-view img").click();
    await page.locator(".file-view .zoomed").waitFor();
    await page.locator(".file-view button").click();
    assert.deepEqual(await page.evaluate(()=>[window.approved.op,window.scheduled.op,JSON.parse(localStorage.board).timers.length]),["allow","allow",1]);
    const changed=await page.evaluate(()=>JSON.parse(localStorage.board));
    assert.deepEqual(changed.notes,[]);
    assert.deepEqual(changed.tasks,[["Тест",true]]);
    assert.deepEqual(changed.events,[["2029-01-02","Проверка"]]);
    await page.evaluate(()=>localStorage.removeItem("board"));
    await page.reload();
    await page.locator(".compose-line textarea").fill("Тест");
    await page.locator(".send").click();
    const live=page.locator(".live");
    const thought=page.locator(".thought");
    await thought.locator("summary").filter({hasText:"Думаю"}).click();
    assert.equal(await thought.locator(".thought-stream").innerText(),"Проверка данных");
    await page.evaluate(()=>window.continueChat());
    await live.filter({hasText:/^Первая$/}).waitFor();
    await page.evaluate(()=>window.continueChat());
    await live.filter({hasText:/^Первая часть$/}).waitFor();
    await page.evaluate(()=>window.continueChat());
    await page.locator(".answer").getByText("Первая часть").waitFor();
    await page.locator(".reply").last().locator(".preview-file").click();
    await page.locator(".file-view img").evaluate(img=>img.decode());
    await page.locator(".file-view button").click();
    assert.equal(await live.isVisible(),false);
    assert.equal(await page.locator(".thread .question").first().evaluate(el=>getComputedStyle(el).backdropFilter),"none");
    // A long conversation must allow the WebView to handle wheel scrolling.
    assert.ok(await page.locator(".thread").evaluate(thread=>{
      const answer=thread.querySelector(".answer");
      const height=answer.style.minHeight;
      const top=thread.scrollTop;
      try{
        answer.style.minHeight="200vh";
        thread.scrollTop=0;
        return thread.scrollHeight>thread.clientHeight && answer.dispatchEvent(
          new WheelEvent("wheel",{bubbles:true,cancelable:true,deltaY:120}));
      }finally{
        answer.style.minHeight=height;
        thread.scrollTop=top;
      }
    }),"Chat wheel event was intercepted");
    assert.equal(await page.locator(".thread .meta").count(),0);
    assert.doesNotMatch(await page.locator(".thread").innerText(),/ток\.|Альма ·/);
    const notices=page.locator(".thread .model-notice");
    assert.equal(await notices.count(),1);
    assert.match(await notices.first().innerText(),/google\/gemma-4-e4b/);
    assert.equal(await thought.count(),2);
    assert.equal(await thought.last().locator("div").isVisible(),false);
    const heading=thought.last().locator("summary");
    assert.equal(await heading.innerText(),"Размышления");
    assert.match(await heading.getAttribute("title"),/1,7 с/);
    await heading.click();
    assert.equal(await thought.last().locator("div").innerText(),"Проверка данных");
    await thought.first().locator("summary").filter({hasText:"Краткое изложение"}).click();
    assert.equal(await thought.first().locator("div").innerText(),"Краткий план");
    assert.equal(await page.locator(".answer").last().innerText(),"Первая часть");
    assert.equal(await page.getByText("Пояснить ответ",{exact:true}).count(),0);
    const actions=page.locator(".answer-actions");
    assert.equal(await actions.first().locator("button:visible").count(),3);
    assert.equal(await actions.first().locator(".usage > span:visible").innerText(),"↓542");
    assert.equal(await actions.nth(1).locator(".usage").count(),0);
    const usage=actions.last().locator(".usage");
    assert.deepEqual(await usage.locator("> span:visible").allInnerTexts(),["↑21,9 тыс.","↓70"]);
    await usage.hover();
    const tip=usage.getByRole("tooltip");
    await tip.waitFor();
    assert.match(await tip.innerText(),/Отправлено: 21\s948\s+Сгенерировано: 70\s+Из кэша: 20\s224\s+Контекст в конце хода: 11\s190\s+Запросов к модели: 2/);
    const more=actions.last().getByLabel("Ещё");
    const menu=page.locator("#reply-menu");
    await more.click();
    await tip.waitFor({state:"hidden"});
    await menu.getByText("Сохранить в заметки").click();
    await menu.waitFor({state:"hidden"});
    await page.waitForFunction(()=>JSON.parse(localStorage.board).notes.at(-1)==="Первая часть");
    await more.click();
    await menu.getByText("Добавить в задачи").click();
    await menu.getByText("Работа").click();
    await page.waitForFunction(()=>JSON.parse(localStorage.board).tasks.at(-1)[0]==="Первая часть");
    assert.equal(await page.evaluate(()=>JSON.parse(localStorage.board).groups.at(-1)),1);
    await more.click();
    await page.keyboard.press("Escape");
    await menu.waitFor({state:"hidden"});
    assert.equal(await thought.last().locator("div").isVisible(),true);
    const composer=page.locator(".compose-line textarea");
    const rows=page.locator(".drawer .chat-row");
    const dialog=page.locator("dialog.mate-dialog[open]");
    await composer.fill("Неотправленный текст");
    await page.locator('.rail [title="История"]').click();
    await rows.first().waitFor();
    assert.equal(await rows.getByLabel("Переименовать чат").count(),0);
    assert.match(await rows.first().locator("small span").innerText(),/6$/);
    await page.getByLabel("Поиск чатов",{exact:true}).fill("  ЧЕРН  ");
    assert.equal(await rows.count(),1);
    assert.equal(await rows.first().locator("strong").innerText(),"Черновик");
    await page.getByLabel("Поиск чатов",{exact:true}).fill("");
    assert.match(await rows.first().locator("small").innerText(),/мин. назад/);
    const drawerBox=await page.locator(".drawer").boundingBox();
    assert.ok(drawerBox.x+drawerBox.width <= (await composer.boundingBox()).x);
    await page.setViewportSize({width:660,height:460});
    const footer=await page.locator("footer").boundingBox();
    for (const selector of [".drawer",".composer"]) {
      const box=await page.locator(selector).boundingBox();
      assert.ok(box.y+box.height<=footer.y);
    }
    await page.setViewportSize({width:1152,height:752});
    await page.locator(".topic button").click();
    assert.equal(await dialog.locator("input").inputValue(),"Старый чат");
    await dialog.locator("input").fill("   ");
    await dialog.getByText("Сохранить").click();
    await dialog.getByText("Введите название").waitFor();
    await dialog.locator("input").fill("  Планы  ");
    await dialog.locator("input").press("Enter");
    await page.locator(".topic strong").getByText("Планы",{exact:true}).waitFor();
    assert.ok(await page.locator(".drawer.expanded").isVisible());
    await rows.last().hover();
    const remove=rows.last().getByLabel("Удалить чат");
    const buttonBox=await remove.boundingBox(), iconBox=await remove.locator("i").boundingBox();
    assert.ok(Math.abs(buttonBox.x+buttonBox.width/2-iconBox.x-iconBox.width/2)<1);
    await rows.last().getByLabel("Удалить чат").click();
    await dialog.getByText("Удалить чат «Черновик»?").waitFor();
    await dialog.getByText("Отмена").click();
    assert.equal(await rows.count(),2);
    await rows.last().getByLabel("Удалить чат").click();
    await dialog.locator(".danger").click();
    await rows.nth(1).waitFor({state:"detached"});
    await page.locator(".topic button").click();
    await dialog.locator("input").fill("Новая тема");
    await dialog.getByText("Сохранить").click();
    await page.locator(".topic strong").getByText("Новая тема").waitFor();
    assert.equal(await composer.inputValue(),"Неотправленный текст");
    assert.equal(await thought.last().locator("div").isVisible(),true);
    await page.keyboard.press("Escape");
    await page.locator('nav [title="Настройки"]').click();
    await page.locator(".category").filter({hasText:"Голос и озвучка"}).click();
    const voices=page.locator("#voice select");
    await voices.locator('option[value="custom:sleepy_mita.json"]').waitFor({state:"attached"});
    assert.deepEqual(await voices.locator('option[value^="custom:"]').allTextContents(),["mita","sleepy_mita","Луна.2"]);
    await page.locator(".category").filter({hasText:"Общее"}).click();
    const activeSubnav=page.locator(".subnav:not([hidden]) .here");
    await activeSubnav.waitFor();
    const markerCentered=el=>{
      const marker=getComputedStyle(el.parentElement,"::after");
      const center=new DOMMatrix(marker.transform).m42;
      return parseFloat(marker.width)>=2 && parseFloat(marker.height)>10 &&
        Math.abs(center-el.offsetTop-el.offsetHeight/2)<1;
    };
    assert.ok(await activeSubnav.evaluate(markerCentered));
    await page.locator('[data-jump="discord"]').click();
    await page.locator('[data-jump="discord"].here').waitFor();
    await activeSubnav.evaluate(el=>Promise.all(el.parentElement.getAnimations({subtree:true}).map(a=>a.finished)));
    assert.ok(await activeSubnav.evaluate(markerCentered));
    await page.emulateMedia({reducedMotion:"reduce"});
    assert.equal(await activeSubnav.evaluate(el=>getComputedStyle(el.parentElement,"::after").transitionDuration),"0s");
    await page.locator('[data-jump="language"]').click();
    await page.locator('[data-jump="language"].here').waitFor();
    assert.ok(await activeSubnav.evaluate(markerCentered));
    await page.emulateMedia({reducedMotion:"no-preference"});
    const save=page.locator("#save-preferences");
    assert.equal(await save.isVisible(),false);
    const toggle=page.locator("#language input");
    await toggle.click();
    await save.waitFor();
    await toggle.click();
    await save.waitFor({state:"hidden"});
    await page.locator(".category").filter({hasText:/ИИ$/}).click();
    const effort=page.locator("#model .track input");
    await effort.press("ArrowRight");
    await page.locator(".thinking > summary span").filter({hasText:"Без рассуждений"}).waitFor({state:"attached"});
    assert.equal(await effort.inputValue(),"1");
    assert.equal(await effort.getAttribute("aria-valuetext"),"Без рассуждений");
    assert.equal(await save.isVisible(),false);
    const profile=page.locator("#model select").first();
    const model=page.locator("#model select").nth(1);
    await profile.selectOption("Codex");
    await page.locator("#model .effort-note").waitFor();
    await notices.filter({hasText:"GPT-Test"}).waitFor({state:"attached"});
    assert.equal(await effort.getAttribute("max"),"5");
    assert.equal(await page.locator('#model b[title="Без рассуждений"]').count(),0);
    await model.selectOption("gpt-other");
    await page.locator('#model b[title="Без рассуждений"]').waitFor({state:"attached"});
    await notices.filter({hasText:"GPT-Other"}).waitFor({state:"attached"});
    await effort.press("ArrowRight");
    await page.locator(".thinking > summary span").filter({hasText:"Без рассуждений"}).waitFor({state:"attached"});
    await profile.selectOption("Local");
    await page.locator('#model .track input[max="4"]').waitFor();
    assert.equal(await effort.inputValue(),"1");
    const name=page.locator("#personality input");
    await name.fill("");
    await save.click();
    await page.getByText("Укажите имя").waitFor();
    assert.equal(await save.isEnabled(),true);
    await name.fill("Мира");
    await save.click();
    await save.waitFor({state:"hidden"});
    await page.locator("#personality button").click();
    await save.waitFor();
    await page.locator("#personality textarea").fill("Тест");
    await save.waitFor({state:"hidden"});
    await page.locator('nav [title="Главная"]').click();
    await page.locator(".thinking > summary").click();
    await page.locator(".models > summary").click();
    await page.locator(".choices button").filter({hasText:/^Авто$/}).click();
    await page.locator(".thinking > summary span").filter({hasText:"Авто"}).waitFor();
    assert.equal(await effort.inputValue(),"0");
    assert.ok(await page.locator(".drawer.expanded").isVisible());
    await rows.first().hover();
    await rows.first().getByLabel("Удалить чат").click();
    await dialog.getByText("Удалить чат «Новая тема»?").waitFor();
    await dialog.locator(".danger").click();
    await page.locator(".hello").waitFor();
    assert.equal(await composer.inputValue(),"");
    assert.equal(await rows.count(),0);
    await open();
    const levels=scope=>scope.locator(".sensor-meter").evaluateAll(bars=>bars.map(bar=>bar.position));
    await tile(6).getByText("82%").waitFor();
    assert.deepEqual(await levels(tile(6)),[0.82,0.21]);
    await tile(6).click();
    assert.deepEqual(await levels(page.locator(".pc-nav")),[0.17,0.82,0.21,0.64]);
    await close();
    // Pinned windows receive the tile's HTML over BroadcastChannel.
    await page.locator('[data-pin="6"]').evaluate(button=>button.click());
    const pinned=await context.newPage();
    await pinned.setViewportSize({width:296,height:196});
    await pinned.addInitScript(()=>window.widgetIndex=6);
    await pinned.goto("http://localhost/widget.html");
    await pinned.getByText("82%").waitFor();
    await pinned.waitForFunction(()=>getComputedStyle(document.body).display==="block" &&
      document.querySelector(".meters").getBoundingClientRect().height>0 && document.styleSheets.length>1);
    assert.ok(await pinned.locator(".computer").evaluate(el=>el.scrollHeight<=el.clientHeight));
    assert.deepEqual(await levels(pinned),[0.82,0.21]);
    await page.evaluate(()=>window.sample={cpu:10,ram:100,gpu:0});
    await pinned.getByText("100%").waitFor();
    assert.deepEqual(await levels(pinned),[1,0]);
    await pinned.close();
    await page.locator('[data-pin="6"]').evaluate(button=>button.click());
    await tile(5).click();
    const amount=page.locator(".converter input");
    await page.locator(".currencies input").nth(1).fill("rub");
    await page.locator(".currencies button").getByText("RUB").click();
    await page.waitForFunction(()=>document.querySelectorAll(".converter input")[1].value==="82,00");
    await amount.nth(1).fill("164");
    assert.equal(await amount.first().inputValue(),"2,00");
    await page.locator(".swap").click();
    await page.locator(".modal-head").getByText("RUB / USD").waitFor();
    assert.match(await tile(5).innerText(),/RUB \/ USD/);
    assert.match(await tile(7).innerText(),/BTC \/ USD/);
    assert.match(await page.locator('[data-pin="5"]').textContent(),/RUB \/ USD/);
    await page.locator(".periods button").last().click();
    await page.locator(".plot").hover();
    await page.locator(".plot output").waitFor();
    await amount.first().press("Escape");
    await page.locator(".desktop .shade").waitFor({state:"detached"});
    await tile(4).click();
    for(const [i,kind] of ["rain","snow","storm","sun","fog","clouds"].entries()){
      await page.locator(".hours button").nth(i).click();
      await page.locator(`.current [data-sky="${kind}"]`).waitFor();
    }
    await page.locator(".location summary").click();
    await page.locator("city-picker input").fill("zzzzz");
    await page.getByText("Города не найдены").waitFor();
    assert.equal(await page.locator("city-picker button").count(),0);
    await page.locator("city-picker input").fill("Моск");
    await page.locator("city-picker button").click();
    await page.waitForFunction(()=>JSON.parse(localStorage.board).city_id===524901);
    await close();
    await catalog("Space Station");
    await tile(12).click();
    await page.locator(".widget-choices button").first().click();
    await tile(12).getByText("42 / 80 онлайн").waitFor();
    await close();
    await catalog("Создать виджет");
    await page.fill(".widget-builder input[name=title]","Проверка");
    await page.fill(".widget-builder textarea","Моя карточка");
    await page.click(".widget-builder .primary");
    await tile(13).click();
    await page.locator("widget-view .pill").click();
    await page.locator(".widget-builder textarea").press("Escape");
    await page.locator(".widget-builder").waitFor({state:"detached"});
    await page.locator("widget-view .pill").click();
    await page.fill(".widget-builder textarea","Сохранено");
    await page.click(".widget-builder .primary");
    await page.waitForFunction(()=>JSON.parse(localStorage.board).layout.tiles.length===14);
    await page.reload();
    await open();
    await tile(13).getByText("Сохранено").waitFor();
    await tile(13).click();
    await page.locator(".desktop .shade").waitFor();
    await page.keyboard.press("Escape");
    await page.locator(".desktop .shade").waitFor({state:"detached"});
    await tile(12).getByText("42 / 80 онлайн").waitFor();
    assert.match(await tile(5).innerText(),/RUB \/ USD/);
    assert.match(await tile(4).innerText(),/Москва/);
    await catalog("Создать виджет");
    await page.fill(".widget-builder input[name=title]","Моя цель");
    await page.selectOption(".widget-builder select","progress");
    await page.fill(".widget-builder input[name=current]","7");
    await page.click(".widget-builder .primary");
    await tile(14).getByText("7 / 10").waitFor();
    assert.equal(await tile(14).locator("progress").getAttribute("value"),"0.7");
    await page.locator("#widgets-toggle").click();
    await page.locator(".pin-tabs button").first().click();
    await page.locator('[data-pin="13"]').click();
    await page.locator('[data-pin="13"][aria-pressed=true]').waitFor();
    await page.locator('footer [title="Обновления"]').click();
    const update=page.locator(".update-card");
    const action=update.locator("button.primary");
    for (const [phase,description] of [
      ["READY 0.1.4-Hotfix","0.1.4-Hotfix"],
      ["READY EDITOR","Закройте редактор VRM"],
      ["READY OVERLAY","Оверлей ещё работает"],
    ]) {
      await page.evaluate(value=>window.updatePhase=value,phase);
      await action.click();
      await update.getByText(description,{exact:false}).waitFor();
      assert.equal(await action.innerText(),"Установить и перезапустить");
    }
    assert.deepEqual(await page.evaluate(()=>window.updateActions.slice(-3)),["check","install","install"]);
    const bare=await context.newPage();
    bare.on("pageerror",error=>errors.push(error.message));
    await bare.addInitScript(fixtures,fs.readFileSync("desktop/widgets/ss14.js","utf8"));
    await bare.addInitScript(()=>window.__MATE_MODULES__={widgets:false,windows:false,assistant:false});
    await bare.goto("http://localhost/");
    await bare.locator(".dragbar").waitFor();
    assert.equal(await bare.locator("nav button").filter({hasText:"Рабочий стол"}).count(),0);
    assert.equal(await bare.locator(".tool-picker,#assistant-tools,.tile[data-widget]").count(),0);
    assert.equal(await bare.locator(".dictate").isVisible(),false);
    assert.equal(await bare.locator(".send").count(),1);
    await bare.locator('footer [title="Настройки модели"]').click();
    assert.equal(await bare.locator('[data-jump="assistant-tools"]').count(),0);
    await bare.close();
    assert.deepEqual(errors,[]);
    console.log("Chat streaming, settings, widgets and optional UI passed");
  } finally {await browser.close()}
})();
