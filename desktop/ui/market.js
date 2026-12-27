(() => {
  const requests = new Map(), day = 86400;
  const valid = rows => Array.isArray(rows) ? rows.filter(p=>Array.isArray(p) && Number.isFinite(p[0]) && Number.isFinite(p[1]) && p[1]>0) : [];
  function historyFor(pair) {
    if (!requests.has(pair)) {
      let saved;
      try { saved=JSON.parse(localStorage["quotes90:"+pair]); } catch {}
      requests.set(pair,{rows:valid(saved?.rows),time:saved?.time||0});
    }
    return requests.get(pair);
  }
  window.preloadChart = (pair, refresh=false) => {
    if(!/^[A-Z0-9]{1,12}-[A-Z0-9]{1,12}$/.test(pair)) return;
    const record = historyFor(pair);
    if(record.pending || (!refresh && Date.now()-record.time < (record.failed?60000:1800000))) return;
    const [text,arg]=pair.split("-");
    record.pending=true;
    const update=()=>document.querySelectorAll("mate-market").forEach(el=>{
      if(el.getAttribute("pair")===pair) el.render();
    });
    update();
    window.__TAURI__.core.invoke("workspace",{input:{op:"chart",text,arg,id:90}})
      .then(data=>{
        const rows=valid(data);
        if(rows.length<2) throw Error();
        record.rows=rows;
        record.failed=false;
        try { localStorage["quotes90:"+pair]=JSON.stringify({time:Date.now(),rows}); } catch {}
      }).catch(()=>{record.failed=true})
      .finally(()=>{record.pending=false;record.time=Date.now();update()});
  };
  const date = t=>new Date(t*1000).toLocaleDateString("ru-RU",{day:"numeric",month:"short",timeZone:"UTC"});
  const number = v=>v.toLocaleString("ru-RU",{minimumFractionDigits:2,maximumFractionDigits:v>=100?2:v>=.1?4:8});
  class Market extends HTMLElement {
    static observedAttributes=["pair","price","quotes"];
    days=30;
    connectedCallback() {
      this.innerHTML=`
        <div class="market-top"><div><div class="spot"></div><small class="movement"></small></div>
        <div class="periods"><button>7 дней</button><button>30 дней</button><button>90 дней</button></div></div>
        <div class="plot">
          <svg viewBox="0 0 640 180" preserveAspectRatio="none" aria-label="Динамика курса" role="img">
            <defs><linearGradient id="tint" x1="0" x2="0" y1="0" y2="1"><stop stop-color="currentColor" stop-opacity=".32"/><stop offset="100%" stop-color="currentColor" stop-opacity="0"/></linearGradient></defs>
            <path class="area" fill="url(#tint)"/>
            <path class="curve" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linejoin="round" stroke-linecap="round" vector-effect="non-scaling-stroke" pathLength="1"/>
          </svg>
          <div class="cross" hidden><span></span></div><output hidden></output>
          <div class="plot-status"></div>
        </div>
        <div class="dates"><span></span><span></span><span></span></div>
        <div class="market-range"><div>Минимум<b></b></div><div>Максимум<b></b></div><small></small></div>`;
      this.querySelectorAll("button").forEach((btn,i)=>btn.onclick=()=>{
        this.days=[7,30,90][i];this.render();
      });
      this.ready=true;
      this.attributeChangedCallback("pair");
    }
    attributeChangedCallback(name){
      if(!this.ready || !this.isConnected) return;
      if(name==="pair") window.preloadChart(this.getAttribute("pair"));
      this.render();
    }
    render(){
      const pair=this.getAttribute("pair");
      if(!this.ready || !pair) return;
      const find=q=>this.querySelector(q);
      const record=historyFor(pair);
      const [base,quote]=pair.split("-");
      const cutoff=Math.floor(Date.now()/86400000)*day-(this.days-1)*day;
      let rows=record.rows.filter(p=>p[0]>=cutoff);
      const fallback=rows.length<2;
      if(fallback) rows=valid(JSON.parse(this.getAttribute("quotes")||"null")).filter(p=>p[0]>=cutoff);
      const price=Number(this.getAttribute("price"))||rows.at(-1)?.[1];
      find(".spot").textContent=price?number(price)+" "+quote:"— "+quote;
      this.querySelectorAll(".periods button").forEach((b,i)=>b.classList.toggle("active",this.days===[7,30,90][i]));
      const plot=find(".plot"),status=find(".plot-status"),cross=find(".cross"),tip=find("output");
      cross.hidden=tip.hidden=true;
      plot.onpointermove=null;
      find(".market-range small").textContent=record.pending?"Обновление…":fallback?"Локальные данные":record.failed?"Сохранённые данные":["BTC","ETH","SOL","LTC"].includes(base)?"Coinbase":"Frankfurter";
      find(".market-range").hidden=find(".dates").hidden=rows.length<2;
      find("svg").toggleAttribute("hidden",rows.length<2);
      status.hidden=rows.length>=2;
      if(rows.length<2){
        status.textContent=record.pending?"Загружаем историю…":"За этот период нет истории курса";
        status.classList.toggle("loading",!!record.pending);
        find(".movement").textContent="1 "+base;
        return;
      }
      const values=rows.map(p=>p[1]), lo=Math.min(...values), hi=Math.max(...values);
      const change=100*(values.at(-1)/values[0]-1);
      this.classList.toggle("falling",change<0);
      find(".movement").textContent=(change>0?"+":"")+change.toFixed(2).replace(".",",")+" % за "+this.days+" дн.";
      const start=rows[0][0], span=rows.at(-1)[0]-start || 1;
      const points=rows.map(([t,v])=>[6+628*(t-start)/span,hi===lo?90:164-148*(v-lo)/(hi-lo)]);
      const path=points.map(([x,y],i)=>(i?"L":"M")+x.toFixed(2)+" "+y.toFixed(2)).join("");
      const line=find(".curve");
      if(line.getAttribute("d")!==path){
        line.setAttribute("d",path);
        find(".area").setAttribute("d",path+"L634 180H6Z");
        if(!matchMedia("(prefers-reduced-motion: reduce)").matches){
          line.animate([{strokeDasharray:"1",strokeDashoffset:"1"},{strokeDasharray:"1",strokeDashoffset:"0"}],{duration:480,easing:"ease-out"});
          find(".area").animate([{opacity:0},{opacity:1}],{duration:480});
        }
      }
      this.querySelectorAll(".dates span").forEach((s,i)=>s.textContent=date(start+span*i/2));
      this.querySelectorAll(".market-range b").forEach((s,i)=>s.textContent=number(i?hi:lo));
      plot.onpointermove=e=>{
        const r=plot.getBoundingClientRect(), x=(e.clientX-r.left)*640/r.width;
        const i=points.reduce((best,p,j)=>Math.abs(p[0]-x)<Math.abs(points[best][0]-x)?j:best,0);
        cross.hidden=tip.hidden=false;
        cross.style.left=points[i][0]/6.4+"%";
        cross.firstElementChild.style.top=points[i][1]/1.8+"%";
        tip.textContent=date(rows[i][0])+" · "+number(rows[i][1])+" "+quote;
        tip.style.left=Math.max(0,Math.min(r.width-tip.offsetWidth,points[i][0]/640*r.width-tip.offsetWidth/2))+"px";
      };
      plot.onpointerleave=()=>{cross.hidden=tip.hidden=true};
    }
  }
  customElements.define("mate-market",Market);
})();

window.choosePair = (current, available) => new Promise(resolve => {
  const pair=current.split("/");
  const popular=["USD","EUR","RUB","GBP","CNY","JPY","KZT","TRY","CHF","BTC","ETH","USDT","SOL"];
  const names={BTC:"Биткоин",ETH:"Эфириум",LTC:"Лайткоин",SOL:"Solana",USDT:"Tether",USDC:"USD Coin",DOGE:"Dogecoin",XRP:"Ripple",TON:"Toncoin",BNB:"BNB",ADA:"Cardano"};
  const labels=new Intl.DisplayNames(["ru"],{type:"currency",fallback:"none"});
  const live=available.split(",").filter(c=>/^[A-Z0-9]{1,12}$/.test(c));
  const options=[...new Set([...(live.length?live:popular),...pair])].map(code=>{
    const rank=popular.indexOf(code);
    const name=names[code]||(/^[A-Z]{3}$/.test(code)&&labels.of(code))||"";
    return {code,name,rank:rank<0?100:rank};
  }).sort((a,b)=>a.rank-b.rank||a.code.localeCompare(b.code));
  const box=document.createElement("dialog");
  box.className="mate-dialog pair-picker";
  box.setAttribute("aria-label","Валютная пара");
  box.innerHTML=`<form><h3>Валютная пара</h3>
    <div class="pair-sides"><button type="button"><small>Базовая</small><b></b></button>
    <button type="button" class="swap" title="Поменять местами">⇄</button>
    <button type="button"><small>Котировка</small><b></b></button></div>
    <input type="search" aria-label="Поиск валюты" placeholder="Код или название валюты" autocomplete="off">
    <section class="pair-options"></section>
    <div><button type="button" class="cancel">Отмена</button><button type="submit" class="primary">Применить</button></div>
  </form>`;
  const search=box.querySelector("input"), list=box.querySelector("section");
  const sides=[...box.querySelectorAll(".pair-sides button:not(.swap)")];
  let side=0,result=null;
  function show(){
    sides.forEach((b,i)=>{
      b.querySelector("b").textContent=pair[i];
      b.setAttribute("aria-pressed",String(i===side));
    });
    const q=search.value.trim().toLowerCase();
    const rows=options.filter(o=>(o.code+" "+o.name).toLowerCase().includes(q));
    list.replaceChildren();
    for(const {code,name} of rows){
      const button=document.createElement("button");
      button.type="button";
      button.disabled=pair[1-side]===code;
      button.classList.toggle("active",pair[side]===code);
      button.innerHTML="<b></b><span></span><i></i>";
      button.firstChild.textContent=code;
      button.children[1].textContent=name;
      if(pair[side]===code)button.lastChild.textContent="✓";
      button.onclick=()=>{pair[side]=code;select(1-side)};
      list.append(button);
    }
    if(!rows.length)list.textContent="Ничего не найдено";
    list.scrollTop=0;
  }
  function select(index){side=index;search.value="";show();search.focus()}
  sides.forEach((btn,i)=>btn.onclick=()=>select(i));
  box.querySelector(".swap").onclick=()=>{pair.reverse();select(side)};
  box.querySelector(".cancel").onclick=()=>box.close();
  search.oninput=show;
  box.onkeydown=e=>{
    e.stopPropagation();
    if(e.target===search && e.key==="Enter" && search.value){
      e.preventDefault();list.querySelector("button:enabled")?.click();
    }
  };
  box.querySelector("form").onsubmit=e=>{e.preventDefault();result=pair.join("/");box.close()};
  box.onclick=e=>{if(e.target===box)box.close()};
  box.onclose=()=>{box.remove();resolve(result)};
  document.body.append(box);box.showModal();select(0);
});
