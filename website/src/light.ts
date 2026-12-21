// Generate a deterministic field of illuminated filaments once per size.
// This stays still on screen, even on high-DPI displays.
const canvas=document.querySelector<HTMLCanvasElement>('#light')!
function draw(){
  const {width:w,height:h}=canvas.getBoundingClientRect()
  const d=Math.min(devicePixelRatio,2)
  canvas.width=Math.floor(w*d);canvas.height=Math.floor(h*d)
  const ctx=canvas.getContext('2d')!
  ctx.scale(d,d)
  const mobile=w<=850
  const cx=mobile?w/2:w/2+Math.min(w*.264,337)
  const cy=mobile?154:h*.5
  const u=(mobile?Math.min(w/540,.72):Math.min(1.1,w/1320))
  ctx.translate(cx,cy);ctx.scale(u,u)
  let seed=81
  const random=()=>{seed=(Math.imul(1664525,seed)+1013904223)>>>0;return seed/4294967296}
  const fade=ctx.createLinearGradient(-620,0,570,0)
  fade.addColorStop(0,'transparent');fade.addColorStop(.33,'#185afbd9')
  fade.addColorStop(.7,'#009affd9');fade.addColorStop(.93,'#0869eead');fade.addColorStop(1,'transparent')
  ctx.globalCompositeOperation='lighter'
  // The two bundles of fine lines follow different three-dimensional paths.
  function pos(x:number,y:number,k:number){
    const warp=x/240
    return k===0? 50-0.36*x+66*Math.sin(warp*1.9+y*1.2)+y*(34+68*Math.cos(warp+0.4)):
      10-.25*x-80*Math.cos(warp*1.6+y*.62)+y*(20+100*Math.sin(warp+.12))
  }
  for(let k=0;k<2;k++){
    for(let i=0;i<=80;i++){
      const t=(i-40)/40
      ctx.globalAlpha=i%10===0?.53:.14+.11*Math.cos(t*3.4)
      ctx.strokeStyle=fade
      ctx.lineWidth=i%10===0?.92:.61
      ctx.beginPath()
      for(let x=-660;x<=650;x+=4)ctx.lineTo(x,pos(x,t,k))
      ctx.stroke()
    }
  }
  for(let i=0;i<630;i++){
    const x=random()*1000-505
    const y=(i%3===0?pos(x,random()*2-1,i%2):random()*630-315)
    const size=random()**5*1.25+.28
    ctx.globalAlpha=(.18+random()*.79)*Math.min(1,(x+510)/180)
    ctx.fillStyle=i%7===0?'#ffaf32':i%4===0?'#22dfff':'#528fff'
    ctx.beginPath();ctx.arc(x,y,size,0,Math.PI*2);ctx.fill()
  }
  for(const [x,y,angle,scale,gold] of [[-232,108,-.48,1,0],[223,-110,-.54,.91,1],[235,33,-.24,.58,0],[-243,-88,-.4,.84,0],[-150,205,-.65,.55,1],[161,-200,-.6,.45,0]]){
    ctx.save();ctx.translate(x,y);ctx.rotate(angle);ctx.scale(scale,scale)
    ctx.globalAlpha=.9
    const trail=ctx.createLinearGradient(-146,0,45,0)
    trail.addColorStop(0,'transparent');trail.addColorStop(.76,gold?'#ffb32c':'#05b7ff')
    trail.addColorStop(.79,'#ffffff');trail.addColorStop(1,'transparent')
    ctx.fillStyle=trail;ctx.fillRect(-146,-.7,191,1.4)
    const glow=ctx.createRadialGradient(0,0,0,0,0,23)
    glow.addColorStop(0,'#ffffff');glow.addColorStop(.07,gold?'#ffe466':'#71eeff');glow.addColorStop(.28,gold?'#ff81005e':'#096bff83');glow.addColorStop(1,'transparent')
    ctx.fillStyle=glow;ctx.fillRect(-24,-24,48,48)
    ctx.restore()
  }
}
new ResizeObserver(draw).observe(canvas)
draw()
export {}
