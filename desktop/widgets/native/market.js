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
    const update=()=>document.querySelectorAll("mate-market,mate-quote").forEach(el=>{
      if(el.snapshot?.pair===pair) el.render();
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
  const symbol=code=>({USD:"$",EUR:"€",RUB:"₽",GBP:"£",JPY:"¥",CNY:"¥",BTC:"₿",KZT:"₸",TRY:"₺"}[code]||code);
  const number=(v,compact=false)=>v.toLocaleString("ru-RU",{
    minimumFractionDigits:2,maximumFractionDigits:v<.01?10:v<.1?6:compact?2:4
  });
  const movement=delta=>delta==null?"—":(delta<0?"▼ ":"▲ ")+Math.abs(delta).toFixed(2)+"%";
  class Quote extends HTMLElement {
    static observedAttributes=["snapshot"];
    connectedCallback(){this.attributeChangedCallback()}
    attributeChangedCallback(){
      if(!this.isConnected || !this.hasAttribute("snapshot")) return;
      this.snapshot=JSON.parse(this.getAttribute("snapshot"));
      this.render();
    }
    series(){
      const {price,pair,quotes}=this.snapshot;
      const record=historyFor(pair);
      const local=valid(quotes);
      const rows=record.rows.length>1?record.rows:local;
      const spot=price||local.at(-1)?.[1]||rows.at(-1)?.[1];
      const last=(local.findLast(([t])=>t<=Date.now()/1000-day && t>Date.now()/1000-day-7200))
        || rows.findLast(([t])=>t<=Date.now()/1000-day);
      return {spot,rows,delta:spot&&last?100*(spot/last[1]-1):null,record};
    }
    render(){
      const {spot,delta}=this.series();
      const quote=this.snapshot.pair.split("-")[1];
      const value=spot?number(spot,true)+" "+symbol(quote):"—";
      this.innerHTML='<div class="money"><div></div><small></small></div>';
      const label=this.querySelector(".money div"), trend=this.querySelector("small");
      label.textContent=value;
      label.style.fontSize="clamp(11px,"+Math.min(31,190/value.length)+"cqw,42px)";
      trend.classList.toggle("down",delta<0);
      trend.textContent=movement(delta);
      trend.hidden=delta==null;
      this.title=this.snapshot.pair.replace("-"," / ") + (this.snapshot.price?"":" · Нет свежего курса");
    }
  }
  customElements.define("mate-quote",Quote);

  const currencyNames=new Intl.DisplayNames(["ru"],{type:"currency",fallback:"none"});
  function currencyName(code){
    const assets={BTC:"Биткоин",ETH:"Эфириум",LTC:"Лайткоин",USDT:"Tether",SOL:"Solana",DOGE:"Dogecoin",XRP:"Ripple"};
    return assets[code]||(/^[A-Z]{3}$/.test(code)&&currencyNames.of(code))||"";
  }
  class Market extends Quote {
    days=7;
    connectedCallback(){
      this.innerHTML=`
        <section>
        <div class="currencies">
          <label>Исходная валюта<input autocomplete="off"><div hidden></div></label>
          <button class="swap" title="Поменять местами">⇆</button>
          <label>Целевая валюта<input autocomplete="off"><div hidden></div></label>
        </div>
        <div class="market-top"><div><b class="spot"></b> <small class="movement"></small></div>
        <div class="periods"><button>7д</button><button>30д</button><button>90д</button></div></div>
        <div class="plot">
          <svg viewBox="0 0 640 180" preserveAspectRatio="none" aria-label="Динамика курса" role="img">
            <defs><linearGradient id="tint" x1="0" x2="0" y1="0" y2="1"><stop stop-color="currentColor" stop-opacity=".32"/><stop offset="100%" stop-color="currentColor" stop-opacity="0"/></linearGradient></defs>
            <path class="area" fill="url(#tint)"/>
            <path class="curve" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round" stroke-linecap="round" vector-effect="non-scaling-stroke" pathLength="1"/>
          </svg>
          <div class="cross" hidden><span></span></div><output hidden></output>
          <div class="plot-status"></div>
        </div>
        <div class="dates"><span></span><span></span><span></span></div>
        <small class="market-status"></small>
        <button class="market-retry" hidden>Обновить</button></section>
        <section class="converter">Конвертер
          <label><input inputmode="decimal" aria-label="Исходная сумма" value="1"><b></b></label>
          <span>=</span><label><input inputmode="decimal" aria-label="Целевая сумма"><b></b></label>
        </section>`;
      this.querySelectorAll(".periods button").forEach((btn,i)=>btn.onclick=()=>{
        this.days=[7,30,90][i];this.render();
      });
      this.querySelector(".market-retry").onclick=()=>this.change(["refresh"]);
      this.amounts=[...this.querySelectorAll(".converter input")];
      this.side=0;
      this.amounts.forEach((input,i)=>input.oninput=()=>{this.side=i;this.convert()});
      this.querySelector(".swap").onclick=()=>this.change(this.pair.slice().reverse());
      this.inputs=[...this.querySelectorAll(".currencies input")];
      this.inputs.forEach((input,i)=>{
        const list=input.nextElementSibling;
        const show=query=>{
          const popular=["USD","EUR","GBP","RUB","UAH","KZT","CNY","JPY","TRY","CHF","BTC","ETH","USDT","SOL"];
          const codes=this.snapshot.codes?.length?this.snapshot.codes:popular;
          const available=[...new Set([...popular.filter(c=>codes.includes(c)),...this.pair,...codes])];
          list.replaceChildren();
          for(const code of available){
            const name=currencyName(code);
            if(!(code+" "+name).toUpperCase().includes(query.trim().toUpperCase()))continue;
            const button=document.createElement("button");
            button.textContent=code;
            button.title=name;
            button.classList.toggle("active",code===this.pair[i]);
            button.onmousedown=e=>e.preventDefault();
            button.onclick=e=>{
              e.preventDefault();
              const pair=this.pair.slice();
              if(code===pair[1-i])pair.reverse();else pair[i]=code;
              input.blur();this.change(pair);
            };
            list.append(button);
          }
          if(!list.children.length)list.textContent="Нет валют";
          list.hidden=false;
          list.scrollTop=0;
        };
        input.onfocus=()=>{input.select();show("")};
        input.onmousedown=e=>{if(document.activeElement!==input){e.preventDefault();input.focus()}};

        input.oninput=()=>show(input.value);
        input.onblur=()=>{list.hidden=true;input.value=this.pair[i]};
        input.onkeydown=e=>{
          e.stopPropagation();
          if(e.key==="Enter")list.querySelector("button")?.click();
          if(e.key==="Escape")input.blur();
        };
      });
      super.connectedCallback();
    }
    change(pair){
      const field=this.parentElement.querySelector(".pair-change");
      field.value=pair.join("-");
      field.dispatchEvent(new Event("change",{bubbles:true}));
    }
    convert(){
      const i=this.side, amount=this.amounts[i].value.replace(/\s/g,"").replace(",",".");
      const value=Number(amount)*(i?1/this.price:this.price);
      this.amounts[1-i].value=amount && this.price && Number.isFinite(value)?number(value,true):"";
    }
    render(){
      if(!this.inputs)return;
      const {pair}=this.snapshot;
      if(pair!==this.key){
        this.key=pair;
        this.pair=pair.split("-");
        this.inputs.forEach((input,i)=>input.value=this.pair[i]);
        this.querySelectorAll(".converter b").forEach((b,i)=>{
          const code=this.pair[i], sign=symbol(code);
          b.textContent=(code===sign?"":sign+" ")+code;
        });
        window.preloadChart(pair);
      }
      const find=q=>this.querySelector(q);
      const {spot,rows:history,delta,record}=this.series();
      this.price=spot;
      this.convert();
      const quote=this.pair[1];
      const end=history.at(-1)?.[0]||0;
      const rows=history.filter(p=>p[0]>end-this.days*day);
      find(".spot").textContent=spot?number(spot)+" "+symbol(quote):"—";
      find(".movement").textContent=movement(delta);
      find(".movement").title="Изменение за сутки";
      this.classList.toggle("falling",delta<0);
      this.querySelectorAll(".periods button").forEach((b,i)=>b.classList.toggle("active",this.days===[7,30,90][i]));
      const plot=find(".plot"),status=find(".plot-status"),cross=find(".cross"),tip=find("output");
      cross.hidden=tip.hidden=true;
      plot.onpointermove=null;
      find(".market-retry").hidden=record.pending||(!record.failed&&!!this.snapshot.price);
      find(".market-status").textContent=record.pending?"Обновление…":!this.snapshot.price&&spot?"Сохранённый курс":record.failed&&rows.length?"Сохранённая история":"";
      find(".dates").hidden=rows.length<2;
      find("svg").toggleAttribute("hidden",rows.length<2);
      status.hidden=rows.length>=2;
      if(rows.length<2){
        status.textContent=record.pending?"Загружаем историю…":"За этот период нет истории курса";
        status.classList.toggle("loading",!!record.pending);
        return;
      }
      const values=rows.map(p=>p[1]), lo=Math.min(...values), hi=Math.max(...values);
      const start=rows[0][0], span=end-start || 1;
      const points=rows.map(([t,v])=>[6+628*(t-start)/span,hi===lo?90:164-148*(v-lo)/(hi-lo)]);
      let path="M"+points[0].join(" ");
      for(let i=1;i<points.length;i++){
        const [x,y]=points[i-1],[u,v]=points[i];
        const dy=j=>{
          const a=points[j-1],b=points[j],c=points[j+1];
          if(!a||!c||(b[1]-a[1])*(c[1]-b[1])<=0)return 0;
          return (c[1]-a[1])/(c[0]-a[0]);
        };
        const dx=(u-x)/3;
        path+="C"+[x+dx,y+dx*dy(i-1),u-dx,v-dx*dy(i),u,v].join(" ");
      }
      const line=find(".curve");
      if(line.getAttribute("d")!==path){
        line.setAttribute("d",path);
        find(".area").setAttribute("d",path+"L634 180H6Z");
        if(!matchMedia("(prefers-reduced-motion: reduce)").matches){
          line.animate([{strokeDasharray:"1",strokeDashoffset:"1"},{strokeDasharray:"1",strokeDashoffset:"0"}],{duration:480,easing:"ease-out"});
          find(".area").animate([{opacity:0},{opacity:1}],{duration:480});
        }
      }
      this.querySelectorAll(".dates span").forEach((s,i)=>s.textContent=i===1?number(lo)+" – "+number(hi):date(i?end:start));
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
