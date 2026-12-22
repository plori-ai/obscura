function _canvasMatrix(m) { return [m.a, m.b, m.c, m.d, m.e, m.f]; }
function _canvasMap(path, m) {
  const result = [];
  for (let i=0; i<path.length;) {
    const verb = path[i++];
    result.push(verb);
    const count = [1,1,2,3,0][verb];
    for (let j=0; j<count; j++) {
      const x=path[i++], y=path[i++];
      result.push(m.a*x+m.c*y+m.e, m.b*x+m.d*y+m.f);
    }
  }
  return result;
}

class Path2D {
  constructor(source) {
    this._data = [];
    this._matrix = new DOMMatrix();
    this._current = this._start = null;
    if (source instanceof Path2D) this.addPath(source);
    else if (source !== undefined) this._append(__obscuraCore.ops.op_canvas_path(String(source)));
  }
  _append(data) {
    for (let i=0; i<data.length;) {
      const verb=data[i++], n=[2,2,4,6,0][verb];
      this._record(verb, data.slice(i,i+n));
      i+=n;
    }
  }
  _record(verb, coords) {
    if (!coords.every(Number.isFinite)) return;
    if (!this._current && verb !== 0) {
      if (verb === 4) return;
      this._record(0, coords.slice(0,2));
    }
    if (verb === 0) this._start = coords;
    this._current = verb === 4 ? this._start : coords.slice(-2);
    this._data.push(verb, ...coords);
  }
  _points(verb, coords) {
    const m = this._matrix, out=[];
    for (let i=0; i<coords.length; i+=2) {
      const x=+coords[i], y=+coords[i+1];
      out.push(m.a*x+m.c*y+m.e, m.b*x+m.d*y+m.f);
    }
    this._record(verb,out);
  }
  addPath(other, transform = {}) {
    if (!(other instanceof Path2D)) throw new TypeError("Expected Path2D");
    this._append(_canvasMap(other._data, DOMMatrix.fromMatrix(transform)));
  }
  moveTo(x,y) { this._points(0,[x,y]); }
  lineTo(x,y) { this._points(1,[x,y]); }
  quadraticCurveTo(x1,y1,x,y) { this._points(2,[x1,y1,x,y]); }
  bezierCurveTo(x1,y1,x2,y2,x,y) { this._points(3,[x1,y1,x2,y2,x,y]); }
  closePath() { this._record(4,[]); }
  rect(x,y,w,h) {
    x=+x; y=+y; w=+w; h=+h;
    if (![x,y,x+w,y+h].every(Number.isFinite)) return;
    this.moveTo(x,y); this.lineTo(x+w,y); this.lineTo(x+w,y+h); this.lineTo(x,y+h); this.closePath();
    this.moveTo(x,y);
  }
  arc(x,y,r,a,b,ccw=false) { this.ellipse(x,y,r,r,0,a,b,ccw); }
  ellipse(x,y,rx,ry,rotation,start,end,ccw=false) {
    const params = [x,y,rx,ry,rotation,start,end].map(Number);
    if (!params.every(Number.isFinite)) return;
    [x,y,rx,ry,rotation,start,end] = params;
    if (rx<0 || ry<0) throw new DOMException("Negative radius","IndexSizeError");
    const tau=2*Math.PI;
    let sweep=end-start;
    if (!ccw && sweep>=tau) sweep=tau;
    else if (ccw && sweep<=-tau) sweep=-tau;
    else if (ccw && sweep>0) sweep=(sweep%tau)-tau;
    else if (!ccw && sweep<0) sweep=tau+(sweep%tau);
    const cr=Math.cos(rotation), sr=Math.sin(rotation);
    const point=(u,v) => [x+rx*u*cr-ry*v*sr, y+rx*u*sr+ry*v*cr];
    this.lineTo(...point(Math.cos(start),Math.sin(start)));
    const parts=Math.ceil(Math.abs(sweep)/(Math.PI/2));
    const delta=sweep/parts, k=4/3*Math.tan(delta/4);
    for (let i=0; i<parts; i++) {
      const a=start+i*delta, b=a+delta, ca=Math.cos(a), sa=Math.sin(a), cb=Math.cos(b), sb=Math.sin(b);
      this.bezierCurveTo(...point(ca-k*sa,sa+k*ca),...point(cb+k*sb,sb-k*cb),...point(cb,sb));
    }
  }
  arcTo(x1,y1,x2,y2,r) {
    [x1,y1,x2,y2,r]=[x1,y1,x2,y2,r].map(Number);
    if (![x1,y1,x2,y2,r].every(Number.isFinite)) return;
    if (r<0) throw new DOMException("Negative radius","IndexSizeError");
    if (!this._current) return this.moveTo(x1,y1);
    const p=this._matrix.inverse().transformPoint({x:this._current[0],y:this._current[1]});
    const a=Math.atan2(p.y-y1,p.x-x1), b=Math.atan2(y2-y1,x2-x1);
    const angle=Math.atan2(Math.sin(b-a),Math.cos(b-a));
    if (!r || (p.x===x1 && p.y===y1) || (x2===x1 && y2===y1) || Math.abs(Math.sin(angle))<1e-12) return this.lineTo(x1,y1);
    const t=r/Math.tan(Math.abs(angle)/2), sign=Math.sign(angle);
    const tx=x1+t*Math.cos(a), ty=y1+t*Math.sin(a);
    const cx=tx-sign*r*Math.sin(a), cy=ty+sign*r*Math.cos(a);
    this.arc(cx,cy,r, a-sign*Math.PI/2, b+sign*Math.PI/2, sign>0);
  }
  roundRect(x,y,w,h,radii=0) {
    [x,y,w,h]=[x,y,w,h].map(Number);
    if (![x,y,w,h].every(Number.isFinite)) return;
    let list = radii != null && typeof radii[Symbol.iterator] === "function" ? Array.from(radii) : [radii];
    if (!list.length || list.length>4) throw new RangeError("Expected one to four radii");
    list=list.map(r=>typeof r==="object" && r!==null ? [+ (r.x ?? 0), + (r.y ?? 0)] : [+r,+r]);
    if (list.some(pair=>pair.some(n=>n<0))) throw new RangeError("Negative radius");
    if (!list.every(pair=>pair.every(Number.isFinite))) return;
    const [a,b=a,c=a,d=b]=list;
    const scale=Math.min(1, ...[[w,a[0]+b[0]],[w,c[0]+d[0]],[h,b[1]+c[1]],[h,d[1]+a[1]]].filter(v=>v[1]>0).map(v=>Math.abs(v[0])/v[1]));
    const sx=Math.sign(w)*scale, sy=Math.sign(h)*scale;
    const corners=[[x+w-b[0]*sx,y+b[1]*sy,b,-Math.PI/2],[x+w-c[0]*sx,y+h-c[1]*sy,c,0],
      [x+d[0]*sx,y+h-d[1]*sy,d,Math.PI/2],[x+a[0]*sx,y+a[1]*sy,a,Math.PI]];
    this.moveTo(x+a[0]*sx,y);
    for (const [cx,cy,r,angle] of corners) {
      const u=r[0]*sx,v=r[1]*sy, co=Math.cos(angle), si=Math.sin(angle), k=4/3*Math.tan(Math.PI/8);
      this.lineTo(cx+u*co,cy+v*si);
      this.bezierCurveTo(cx+u*(co-k*si),cy+v*(si+k*co),cx+u*(-si+k*co),cy+v*(co+k*si),cx-u*si,cy+v*co);
    }
    this.closePath(); this.moveTo(x,y);
  }
}

globalThis.Path2D = Path2D;
const _canvasComposites = "source-over source-in source-out source-atop destination-over destination-in destination-out destination-atop lighter copy xor multiply screen overlay darken lighten color-dodge color-burn hard-light soft-light difference exclusion hue saturation color luminosity".split(" ");
const _canvasDefaults = {
  fillStyle:"#000000", strokeStyle:"#000000", lineWidth:1, lineCap:"butt", lineJoin:"miter", miterLimit:10,
  lineDashOffset:0, font:"10px sans-serif", textAlign:"start", textBaseline:"alphabetic", direction:"inherit", lang:"inherit",
  globalAlpha:1, globalCompositeOperation:"source-over", shadowBlur:0, shadowColor:"rgba(0, 0, 0, 0)",
  shadowOffsetX:0, shadowOffsetY:0, imageSmoothingEnabled:true, filter:"none",
};
function _canvasInk(value, el) {
  return el.isConnected && /currentcolor/i.test(value) ? getComputedStyle(el).color : "";
}
function _canvasDark(value, el) {
  return el.isConnected && /light-dark|canvas|button|field|highlight|mark|accent|selecteditem|graytext|linktext/i.test(value) &&
    getComputedStyle(el).colorScheme === "dark";
}
function _canvasColor(value, el) {
  const css = String(value);
  const color = __obscuraCore.ops.op_canvas_color(css, _canvasInk(css, el), _canvasDark(css, el));
  return color.length === 4 ? color : null;
}

class CanvasGradient {
  constructor(coords, el) { this.coords=coords; this.stops=[]; this._canvas=el; }
  addColorStop(offset, value) {
    offset=Number(offset);
    if (!(offset>=0 && offset<=1)) throw new DOMException("Invalid gradient offset","IndexSizeError");
    const rgba=_canvasColor(value,this._canvas);
    if (!rgba) throw new DOMException("Invalid color","SyntaxError");
    this.stops.push([offset,rgba]);
    this.stops.sort((a,b)=>a[0]-b[0]);
  }
}
globalThis.CanvasGradient = CanvasGradient;

class CanvasPattern {
  constructor(image, repetition) {
    this._image=image;
    this._repetition=repetition;
    this._matrix=new DOMMatrix();
  }
  setTransform(matrix={}) { this._matrix=DOMMatrix.fromMatrix(matrix); }
}
globalThis.CanvasPattern=CanvasPattern;

class _RasterCanvas2D extends _Canvas2D {
  _resetDrawingState() {
    this._state = {..._canvasDefaults, parsedFont:{family:"sans-serif",size:10,italic:false,weight:400}, dash:[], matrix:new DOMMatrix(), clips:[]};
    this._stateStack=[];
    this.beginPath();
  }
  reset() { this._buf.fill(0); this._resetDrawingState(); this._markPaintDamage(); }
  save() { this._stateStack.push({...this._state}); }
  restore() { if (this._stateStack.length) this._state=this._stateStack.pop(); }
  getTransform() { return DOMMatrix.fromMatrix(this._state.matrix); }
  setTransform(a,b,c,d,e,f) {
    const m=arguments.length<=1 ? DOMMatrix.fromMatrix(a) : new DOMMatrix([a,b,c,d,e,f].map(Number));
    if (_canvasMatrix(m).every(Number.isFinite)) this._state.matrix=m;
  }
  transform(a,b,c,d,e,f) {
    const values=[a,b,c,d,e,f].map(Number);
    if (values.every(Number.isFinite)) this._state.matrix=this._state.matrix.multiply(new DOMMatrix(values));
  }
  resetTransform() { this._state.matrix=new DOMMatrix(); }
  translate(x,y) { this.transform(1,0,0,1,x,y); }
  rotate(a) { const c=Math.cos(a),s=Math.sin(a); this.transform(c,s,-s,c,0,0); }
  scale(x,y) { this.transform(x,0,0,y,0,0); }
  setLineDash(segments) {
    const d=Array.from(segments,Number);
    if (d.every(n=>Number.isFinite(n) && n>=0)) this._state.dash=d.length%2 ? d.concat(d) : d;
  }
  getLineDash() { return this._state.dash.slice(); }
  beginPath() { this._currentPath=new Path2D(); }
  _pathData(p) { return p instanceof Path2D ? _canvasMap(p._data,this._state.matrix) : this._currentPath._data; }
  isPointInPath(p,x,y,rule) {
    const data=this._pathData(p);
    if (!(p instanceof Path2D)) { rule=y; y=x; x=p; }
    if (!Number.isFinite(+x) || !Number.isFinite(+y)) return false;
    const commands=[];
    for (let i=0;i<data.length;) {
      const verb=data[i++], count=[2,2,4,6,0][verb];
      commands.push(["M","L","Q","C","Z"][verb],...data.slice(i,i+count));
      i+=count;
    }
    return __obscuraCore.ops.op_svg_contains(commands.join(" "),+x,+y,rule==="evenodd");
  }
  _pen() {
    const s=this._state;
    return {width:s.lineWidth, cap:s.lineCap, join:s.lineJoin, miter:s.miterLimit, dash:s.dash, offset:s.lineDashOffset};
  }
  isPointInStroke(p,x,y) {
    const data=this._pathData(p);
    if (!(p instanceof Path2D)) { y=x; x=p; }
    if (!Number.isFinite(+x) || !Number.isFinite(+y)) return false;
    return __obscuraCore.ops.op_canvas_stroke_contains(data,_canvasMatrix(this._state.matrix),this._pen(),+x,+y);
  }
  clip(p,rule) {
    this._state.clips=this._state.clips.concat([[this._pathData(p).slice(), (rule ?? p)==="evenodd"]]);
  }
  _brush(value) {
    if (value instanceof CanvasGradient) return {kind:"Gradient",coords:value.coords,stops:value.stops,matrix:_canvasMatrix(this._state.matrix)};
    if (value && value.kind === "Image") return value;
    return {kind:"Solid",color:_canvasColor(value,this.canvas)};
  }
  _paint(data, style, stroke=false, evenodd=false, clear=false, source=0, text=null) {
    if (!text && !data.length) return;
    const s=this._state;
    const shadow=s.shadowColor !== _canvasDefaults.shadowColor && (s.shadowOffsetX || s.shadowOffsetY || s.shadowBlur);
    let clips=s.clips;
    if (style instanceof CanvasPattern) {
      const image=style._image, repeat=style._repetition, matrix=s.matrix.multiply(style._matrix);
      if (repeat!=="repeat") {
        const inverse=matrix.inverse();
        const corners=[[0,0],[this._w,0],[0,this._h],[this._w,this._h]].map(([x,y])=>inverse.transformPoint({x,y}));
        const xs=corners.map(p=>p.x), ys=corners.map(p=>p.y);
        const left=repeat==="repeat-x" ? Math.min(...xs)-1 : 0, right=repeat==="repeat-x" ? Math.max(...xs)+1 : image.width;
        const top=repeat==="repeat-y" ? Math.min(...ys)-1 : 0, bottom=repeat==="repeat-y" ? Math.max(...ys)+1 : image.height;
        const extent=new Path2D();
        extent._matrix=matrix;
        extent.rect(left,top,right-left,bottom-top);
        clips=clips.concat([[extent._data,false]]);
      }
      source=image._nid;
      style={kind:"Image",matrix:_canvasMatrix(matrix),smooth:s.imageSmoothingEnabled,repeat:true};
    }
    const drawn=__obscuraCore.ops.op_canvas_draw(this.canvas._nid,source,_realmFrameId,{
      path:data, text, filter:clear || s.filter==="none" ? null : s.filter, matrix:_canvasMatrix(s.matrix), clips, evenodd, style:this._brush(style),
      stroke:stroke ? this._pen() : null,
      alpha:clear ? 1 : s.globalAlpha, composite:clear ? "clear" : s.globalCompositeOperation,
      shadow:!clear && shadow ? [_canvasColor(s.shadowColor,this.canvas),s.shadowOffsetX,s.shadowOffsetY,s.shadowBlur] : null,
    });
    if (drawn) this._markPaintDamage();
  }
  fill(p,rule) { this._paint(this._pathData(p),this.fillStyle,false,(rule ?? p)==="evenodd"); }
  stroke(p) { this._paint(this._pathData(p),this.strokeStyle,true); }
  _rectangle(x,y,w,h) {
    const path=new Path2D(); path._matrix=this._state.matrix; path.rect(x,y,w,h); return path._data;
  }
  fillRect(x,y,w,h) { if (+w && +h) this._paint(this._rectangle(x,y,w,h),this.fillStyle); }
  clearRect(x,y,w,h) { if (+w && +h) this._paint(this._rectangle(x,y,w,h),"black",false,false,true); }
  strokeRect(x,y,w,h) { this._paint(this._rectangle(x,y,w,h),this.strokeStyle,true); }
  _textSpec(text,x,y,maxWidth) {
    const {family,size,italic,weight}=this._state.parsedFont;
    const rtl=(this.direction === "inherit" ? getComputedStyle(this.canvas).direction : this.direction) === "rtl";
    const align=this.textAlign==="start" ? (rtl ? "right" : "left") : this.textAlign==="end" ? (rtl ? "left" : "right") : this.textAlign;
    return {content:String(text).replace(/[\t\n\r\f]/g," "),family,size,italic,weight,
      align,baseline:this.textBaseline,x:+x,y:+y,max_width:maxWidth===undefined ? null : +maxWidth};
  }
  measureText(t) {
    const [width=0,actualBoundingBoxLeft=0,actualBoundingBoxRight=0,actualBoundingBoxAscent=0,actualBoundingBoxDescent=0,
      fontBoundingBoxAscent=0,fontBoundingBoxDescent=0,emHeightAscent=0,emHeightDescent=0,hangingBaseline=0,
      alphabeticBaseline=0,ideographicBaseline=0]=__obscuraCore.ops.op_canvas_measure(_realmFrameId,this._textSpec(t,0,0));
    return {width,actualBoundingBoxLeft,actualBoundingBoxRight,actualBoundingBoxAscent,actualBoundingBoxDescent,
      fontBoundingBoxAscent,fontBoundingBoxDescent,emHeightAscent,emHeightDescent,hangingBaseline,alphabeticBaseline,ideographicBaseline};
  }
  fillText(t,x,y,maxWidth) {
    if (Number.isFinite(+x) && Number.isFinite(+y) && (maxWidth===undefined || +maxWidth>0))
      this._paint([],this.fillStyle,false,false,false,0,this._textSpec(t,x,y,maxWidth));
  }
  strokeText(t,x,y,maxWidth) {
    if (Number.isFinite(+x) && Number.isFinite(+y) && (maxWidth===undefined || +maxWidth>0))
      this._paint([],this.strokeStyle,true,false,false,0,this._textSpec(t,x,y,maxWidth));
  }
  createConicGradient(angle,x,y) {
    return new CanvasGradient([+angle,+x,+y],this.canvas);
  }
  createLinearGradient(...coords) { return new CanvasGradient(coords.map(Number),this.canvas); }
  createRadialGradient(...coords) {
    if (coords[2]<0 || coords[5]<0) throw new DOMException("Negative radius","IndexSizeError");
    return new CanvasGradient(coords.map(Number),this.canvas);
  }
  createPattern(image,repetition) {
    const repeat=String(repetition ?? "") || "repeat";
    if (!["repeat","repeat-x","repeat-y","no-repeat"].includes(repeat)) throw new DOMException("Invalid repetition","SyntaxError");
    if (image instanceof ImageBitmap || image instanceof OffscreenCanvas) image=image._canvas;
    const canvas=image instanceof HTMLCanvasElement;
    if (!canvas && !(image instanceof HTMLImageElement)) throw new TypeError("Expected an image source");
    const snapshot=this.canvas.ownerDocument.createElement("canvas");
    snapshot.width=canvas ? image.width : image.naturalWidth;
    snapshot.height=canvas ? image.height : image.naturalHeight;
    if (!snapshot.width || !snapshot.height) {
      if (canvas) throw new DOMException("Empty image","InvalidStateError");
      return null;
    }
    snapshot.getContext("2d").drawImage(image,0,0);
    return new CanvasPattern(snapshot,repeat);
  }
  drawImage(image,...args) {
    if (image instanceof ImageBitmap || image instanceof OffscreenCanvas) image=image._canvas;
    const canvas = image instanceof HTMLCanvasElement;
    if (!canvas && !(image instanceof HTMLImageElement)) throw new TypeError("Expected an image source");
    const iw=canvas ? image.width : image.naturalWidth, ih=canvas ? image.height : image.naturalHeight;
    if (!canvas && (!iw || !ih)) return;
    if (!iw || !ih) throw new DOMException("Empty image","InvalidStateError");
    let sx=0,sy=0,sw=iw,sh=ih,dx,dy,dw=iw,dh=ih;
    args=args.map(Number);
    if (args.length===2) [dx,dy]=args;
    else if (args.length===4) [dx,dy,dw,dh]=args;
    else if (args.length===8) [sx,sy,sw,sh,dx,dy,dw,dh]=args;
    else throw new TypeError("Invalid drawImage arguments");
    if (!args.every(Number.isFinite) || !(sw && sh && dw && dh)) return;
    if (sw<0) {sx+=sw; sw=-sw;} if (sh<0) {sy+=sh; sh=-sh;}
    if (dw<0) {dx+=dw; dw=-dw;} if (dh<0) {dy+=dh; dh=-dh;}
    const rx=dw/sw, ry=dh/sh, left=Math.max(0,sx), top=Math.max(0,sy);
    const width=Math.min(iw,sx+sw)-left, height=Math.min(ih,sy+sh)-top;
    if (width<=0 || height<=0 || (canvas && !image.getContext("2d") && !_videoGL?.copy(image)
        && !__obscuraCore.ops.op_native_webgl_present?.(image._nid, _realmFrameId))) return;
    const matrix=this._state.matrix.translate(dx-sx*rx,dy-sy*ry).scale(rx,ry);
    const rect=this._rectangle(dx+(left-sx)*rx,dy+(top-sy)*ry,width*rx,height*ry);
    this._paint(rect,{kind:"Image",matrix:_canvasMatrix(matrix),smooth:this.imageSmoothingEnabled,repeat:false},false,false,false,image._nid);
  }
  getImageData(x,y,w,h) {
    [x,y,w,h]=[x,y,w,h].map(n=>Number(n)|0);
    if (!w || !h) throw new DOMException("Empty rectangle","IndexSizeError");
    if (w<0) {x+=w;w=-w;} if (h<0) {y+=h;h=-h;}
    const result=super.getImageData(x,y,w,h);
    const data=result.data;
    for (let i=0; i<data.length; i+=4) {
      const a=data[i+3];
      if (a && a<255) for (let j=i; j<i+3; j++) data[j]=Math.round(data[j]*255/a);
    }
    return new ImageData(data,w);
  }
  putImageData(image,dx,dy,x=0,y=0,w=image.width,h=image.height) {
    [dx,dy,x,y,w,h]=[dx,dy,x,y,w,h].map(n=>Number(n)|0);
    if (w<0) {x+=w;w=-w;} if (h<0) {y+=h;h=-h;}
    const left=Math.max(0,x,-dx), top=Math.max(0,y,-dy);
    const right=Math.min(image.width,x+w,this._w-dx), bottom=Math.min(image.height,y+h,this._h-dy);
    for (let row=top;row<bottom;row++) for (let col=left;col<right;col++) {
      const src=(row*image.width+col)*4,dst=((row+dy)*this._w+col+dx)*4,a=image.data[src+3];
      for (let j=0;j<3;j++) this._buf[dst+j]=Math.round(image.data[src+j]*a/255);
      this._buf[dst+3]=a;
    }
    if (right>left && bottom>top) this._markPaintDamage();
  }
}
for (const name of ["moveTo","lineTo","closePath","arc","arcTo","ellipse","rect","roundRect","quadraticCurveTo","bezierCurveTo"]) {
  _RasterCanvas2D.prototype[name]=function(...args) {
    this._currentPath._matrix=this._state.matrix;
    this._currentPath[name](...args);
  };
}
const _canvasEnums = {
  globalCompositeOperation:_canvasComposites, lineCap:["butt","round","square"], lineJoin:["round","bevel","miter"],
  textAlign:["start","end","left","right","center"], textBaseline:["alphabetic","top","bottom","middle","hanging","ideographic"],
  direction:["ltr","rtl","inherit"],
};
for (const [name,initial] of Object.entries(_canvasDefaults)) {
  Object.defineProperty(_RasterCanvas2D.prototype,name,{configurable:true,enumerable:true,
    get() { return this._state[name]; },
    set(value) {
      if (name==="fillStyle" || name==="strokeStyle" || name==="shadowColor") {
        if (name==="shadowColor" || !(value instanceof CanvasGradient || value instanceof CanvasPattern)) {
          const css = String(value);
          value = __obscuraCore.ops.op_canvas_color_style(css, _canvasInk(css, this.canvas), _canvasDark(css, this.canvas));
          if (value == null) return;
        }
      } else if (typeof initial==="number") {
        value=Number(value);
        if (!Number.isFinite(value) || (["lineWidth","miterLimit"].includes(name) && value<=0) ||
            (name==="globalAlpha" && (value<0 || value>1)) || (name==="shadowBlur" && value<0)) return;
      } else if (typeof initial==="boolean") value=Boolean(value);
      else {
        value=String(value);
        if (_canvasEnums[name] && !_canvasEnums[name].includes(value)) return;
        if (name==="font") {
          const font=__obscuraCore.ops.op_canvas_font(_realmFrameId,this.canvas._nid,this.canvas.ownerDocument.documentElement?._nid || 0,value);
          if (!font) return;
          this._state.parsedFont=font;
          value=font.css;
        }
        if (name==="filter" && !CSS.supports("filter",value)) return;
      }
      this._state[name]=value;
    },
  });
}
