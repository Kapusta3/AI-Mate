// Keep transient drag geometry out of the saved board until pointer-up.
(() => {
  const overlap = ([x,y,w,h],[a,b,c,d]) => x<a+c && a<x+w && y<b+d && b<y+h;
  const clamp = (n,min,max) => Math.min(max,Math.max(min,n));
  const motion = () => !matchMedia("(prefers-reduced-motion: reduce)").matches;
  function arrange(original, ids, active, target) {
    const next = original.slice();
    next[active] = target;
    const displaced = ids.filter(i => i!==active && overlap(original[i],target));
    const fixed = ids.filter(i => !displaced.includes(i));
    for (const i of displaced) {
      const [x,y,w,h] = original[i];
      const [a,b] = original[active];
      const free = r => r[0]+w<=12 && fixed.every(j=>!overlap(r,next[j]));
      let best = [a,b,w,h];
      if (!free(best)) {
        let cost = Infinity;
        const rows = new Set([0,y,b]);
        for (const j of fixed) {
          const [,top,,height] = next[j];
          rows.add(top+height);
          if (top>=h) rows.add(top-h);
        }
        for (const row of rows) for(let col=0;col<=12-w;col++) {
          const score = (col-x)**2 + (row-y)**2;
          const candidate = [col,row,w,h];
          if (score<cost && free(candidate)) { best=candidate; cost=score; }
        }
      }
      next[i] = best;
      fixed.push(i);
    }
    return next;
  }

  let cancel;
  document.addEventListener("pointerdown",e=>{
    const tile = e.target.closest(".tiles.arranging .tile");
    if (!tile || e.button!==0 || !e.isPrimary || e.target.closest("button")) return;
    cancel?.();
    e.preventDefault();
    const grid=tile.parentElement, board=grid.parentElement;
    const id=Number(tile.dataset.widget), resizing=!!e.target.closest(".resize");
    const original=JSON.parse(grid.dataset.layout);
    const [x,y,w,h]=original[id];
    const tiles = [...grid.querySelectorAll(".tile:not([hidden])")];
    const ids=tiles.map(t=>Number(t.dataset.widget));
    const css=getComputedStyle(grid), gap=parseFloat(css.columnGap);
    const unit=(grid.clientWidth+gap)/12;
    const step=parseFloat(css.gridAutoRows)+parseFloat(css.rowGap);
    const startScroll=board.scrollTop, maxRow=Math.ceil(grid.clientHeight/step);
    const preview=document.createElement("div");
    preview.className="drop-target";
    grid.append(preview);
    tile.setPointerCapture(e.pointerId);
    tile.classList.add("dragging");
    let last=e, frame, next=original, key="", moved=false;
    const shift=(t,dx,dy)=>t.style.translate=dx+"px "+dy+"px";
    function draw() {
      const dx=last.clientX-e.clientX, dy=last.clientY-e.clientY+board.scrollTop-startScroll;
      if (!moved && Math.abs(dx)+Math.abs(dy)<3) return;
      moved=true;
      const col=Math.round(dx/unit), row=Math.round(dy/step);
      const target=resizing
        ? [x,y,clamp(w+col,2,12-x),clamp(h+row,2,10)]
        : [clamp(x+col,0,12-w),clamp(y+row,0,maxRow),w,h];
      if (resizing) {
        tile.style.width=clamp(w*unit+dx,2*unit,(12-x)*unit)-gap+"px";
        tile.style.height=clamp(h*step+dy,2*step,10*step)-gap+"px";
      } else {
        shift(tile,clamp(dx,-x*unit,(12-x-w)*unit),clamp(dy,-y*step,(maxRow-y)*step));
      }
      if (key===target.join()) return;
      key=target.join();
      next=arrange(original,ids,id,target);
      const [a,b,c,d]=target;
      preview.style.gridArea=(b+1)+" / "+(a+1)+" / span "+d+" / span "+c;
      for (const t of tiles) {
        const i=+t.dataset.widget;
        if(i!==id) shift(t,(next[i][0]-original[i][0])*unit,(next[i][1]-original[i][1])*step);
      }
    }
    function tick(){
      if(!grid.classList.contains("arranging") || !grid.clientWidth || tile.hidden) return finish(false);
      const bounds=board.getBoundingClientRect();
      const top=bounds.top+parseFloat(getComputedStyle(board).paddingTop);
      if (moved) {
        const speed=Math.max(0,last.clientY-bounds.bottom+36)-Math.max(0,top+36-last.clientY);
        if(speed) board.scrollTop+=clamp(speed*.28,-15,15);
      }
      draw();
      frame=requestAnimationFrame(tick);
    }
    const move=ev=>{if(ev.pointerId===e.pointerId)last=ev};
    const up=ev=>{if(ev.pointerId===e.pointerId){last=ev;draw();finish(true)}};
    const abort=()=>finish(false);
    const escape=ev=>{if(ev.key==="Escape"){ev.stopImmediatePropagation();abort()}};
    function finish(save){
      cancel=null;
      cancelAnimationFrame(frame);
      tile.removeEventListener("pointermove",move);
      tile.removeEventListener("pointerup",up);
      tile.removeEventListener("lostpointercapture",abort);
      window.removeEventListener("keydown",escape,true);
      window.removeEventListener("resize",abort);
      window.removeEventListener("blur",abort);
      if(tile.hasPointerCapture(e.pointerId))tile.releasePointerCapture(e.pointerId);
      const before=tiles.map(t=>t.getBoundingClientRect());
      preview.remove();
      for(const t of tiles) {
        t.style.transition="none";
        t.style.translate="";
      }
      tile.style.width=tile.style.height="";
      tile.classList.remove("dragging");
      if(save && moved && grid.dataset.layout===JSON.stringify(original)){
        const input=document.getElementById("commit-layout");
        input.value=JSON.stringify(next);
        input.dispatchEvent(new Event("change",{bubbles:true}));
      }
      requestAnimationFrame(()=>{
        tiles.forEach((t,i)=>{
          const r=t.getBoundingClientRect(), from=before[i];
          t.style.transition="";
          if(!motion() || !r.width) return;
          const delta=(from.left-r.left)+"px "+(from.top-r.top)+"px";
          t.animate([{translate:delta,width:from.width+"px",height:from.height+"px"},
            {translate:"0px 0px",width:r.width+"px",height:r.height+"px"}],
            {duration:220,easing:"cubic-bezier(.2,.8,.25,1)"});
        });
      });
    }
    cancel=abort;
    tile.addEventListener("pointermove",move);
    tile.addEventListener("pointerup",up);
    tile.addEventListener("lostpointercapture",abort);
    window.addEventListener("keydown",escape,true);
    window.addEventListener("resize",abort);
    window.addEventListener("blur",abort);
    frame=requestAnimationFrame(tick);
  });
})();
