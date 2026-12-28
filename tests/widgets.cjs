// Run from the repository root after Trunk, with playwright-core and Edge available.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const { chromium } = require("playwright-core");

function fixtures(source) {
  const rates={USD:"1", RUB:"82", EUR:"0.92", BTC:"0.00002"};
  const empty={chats:[],id:0,previews:[],turns:[],draft:""};
  let chats=[[7,"Старый чат"],[8,"Черновик"]];
  let prefs={name:"Альма",instruction:"Тест",general:{}};
  let active={name:"Local",url:"http://127.0.0.1:1234/v1",model:"google/gemma-4-e4b",effort:"",codex:false,remember:false};
  const profiles=[active,{...active,name:"Codex",url:"",codex:true,model:"gpt-test"}];
  window.__TAURI__={core:{Channel:class {},invoke:async(cmd,{input,deltas}={})=>{
    if(cmd==="updates")return ["0.1.1",false,"IDLE"];
    if(cmd==="models")return input.config.codex
      ? [["gpt-test",["low","medium","high","xhigh","max"]],["gpt-other",["none","low","medium"]]]
      : [[input.config.model,[]]];
    if(cmd==="apply"){
      active=input.config;
      profiles[profiles.findIndex(p=>p.name===active.name)]=active;
    }
    if(cmd==="settings"||cmd==="apply")return {profiles,active};
    if(cmd==="open_chat")return empty;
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
        reasoning:[{text:"",summary:true,ms:null},{text:"Краткий план",summary:true,ms:600},
          {text:"Проверка данных",summary:false,ms:1720}]};
    }
    if(cmd==="background")return [];
    switch(input?.op){
      case "rename":
        return chats=chats.map(([id,name])=>[id,id===input.id?input.text:name]);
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
        return JSON.parse(localStorage.board||"{}");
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
    const page=await browser.newPage({viewport:{width:1152,height:752}});
    const errors=[];
    page.on("pageerror",error=>{console.error(error.message);errors.push(error.message)});
    page.setDefaultTimeout(15000);
    await page.route("http://localhost/**",route=>{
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
    await page.goto("http://localhost/");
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
    assert.equal(await live.isVisible(),false);
    assert.equal(await page.locator(".thread .meta").count(),0);
    assert.doesNotMatch(await page.locator(".thread").innerText(),/ток\.|Альма ·/);
    const notices=page.locator(".thread .model-notice");
    assert.equal(await notices.count(),1);
    assert.match(await notices.first().innerText(),/google\/gemma-4-e4b/);
    assert.equal(await thought.count(),2);
    assert.equal(await thought.last().locator("div").isVisible(),false);
    await thought.last().locator("summary").filter({hasText:"Думала 1.7 с"}).click();
    assert.equal(await thought.last().locator("div").innerText(),"Проверка данных");
    await thought.first().locator("summary").filter({hasText:"Краткое изложение"}).click();
    assert.equal(await thought.first().locator("div").innerText(),"Краткий план");
    assert.equal(await page.locator(".answer").last().innerText(),"Первая часть");
    assert.equal(await page.getByText("Пояснить ответ",{exact:true}).count(),0);
    assert.equal(await page.locator(".answer-actions").first().locator("button:visible").count(),1);
    const composer=page.locator(".compose-line textarea");
    const rows=page.locator(".drawer .chat-row");
    const dialog=page.locator("dialog.mate-dialog[open]");
    await composer.fill("Неотправленный текст");
    await page.locator('.rail [title="История"]').click();
    await rows.last().getByLabel("Переименовать чат").click();
    assert.equal(await dialog.locator("input").inputValue(),"Черновик");
    await dialog.locator("input").fill("   ");
    await dialog.getByText("Сохранить").click();
    await dialog.getByText("Введите название").waitFor();
    await dialog.locator("input").fill("  Планы  ");
    await dialog.locator("input").press("Enter");
    await rows.last().getByText("Планы",{exact:true}).waitFor();
    await rows.last().getByLabel("Удалить чат").click();
    await dialog.getByText("Удалить чат «Планы»?").waitFor();
    await dialog.getByText("Отмена").click();
    assert.equal(await rows.count(),2);
    await rows.last().getByLabel("Удалить чат").click();
    await dialog.locator(".danger").click();
    await rows.nth(1).waitFor({state:"detached"});
    await rows.first().getByLabel("Переименовать чат").click();
    await dialog.locator("input").fill("Новая тема");
    await dialog.getByText("Сохранить").click();
    await page.locator(".topic strong").getByText("Новая тема").waitFor();
    assert.equal(await composer.inputValue(),"Неотправленный текст");
    assert.equal(await thought.last().locator("div").isVisible(),true);
    await page.keyboard.press("Escape");
    await page.locator('nav [title="Настройки"]').click();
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
    await page.locator('.rail [title="История"]').click();
    await rows.first().getByLabel("Удалить чат").click();
    await dialog.getByText("Удалить чат «Новая тема»?").waitFor();
    await dialog.locator(".danger").click();
    await page.locator(".hello").waitFor();
    assert.equal(await composer.inputValue(),"");
    assert.equal(await rows.count(),0);
    await open();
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
    assert.deepEqual(errors,[]);
    console.log("Chat streaming, settings and widgets passed");
  } finally {await browser.close()}
})();
