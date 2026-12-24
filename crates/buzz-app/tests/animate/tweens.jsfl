(function(){
var OUT="file:///C|/Users/singh/AppData/Local/Temp/claude/49f6448a5e41956e/2ba8cb21-6d73-4e99-9a80-56d95c240748/scratchpad/an/tweens.json";
var res=[], doc=fl.createDocument("timeline"); var n=0;
function R(v){ return Math.round(v*100)/100; }
function M(e){ var m=e.matrix; var p=e.getTransformationPoint?e.getTransformationPoint():{x:0,y:0}; return e.elementType+(e.isGroup?"(group)":"")+(e.name?":"+e.name:"")+" ["+[R(m.a),R(m.b),R(m.c),R(m.d),R(m.tx),R(m.ty)].join(",")+"] box "+[R(e.left),R(e.top),R(e.left+e.width),R(e.top+e.height)].join(",")+" pivot "+R(p.x)+","+R(p.y); }
function dump(){ var t=doc.getTimeline(), o=[]; for (var i=0;i<t.layerCount;i++){ var fr=t.layers[i].frames[0]; var es=[]; for (var k=0;k<fr.elements.length;k++) es.push(M(fr.elements[k])); o.push(t.layers[i].name+": "+es.join(" ; ")); } return o.join(" // ")+" | selected "+doc.selection.length; }
function clean(){ while(doc.getTimeline().layerCount>1) doc.getTimeline().deleteLayer(0); doc.selectAll(); if(doc.selection.length) doc.deleteSelection(); doc.getTimeline().setSelectedLayers(0); doc.getTimeline().layers[0].name="L"; }
// a symbol w x h placed with its top left at x,y ; reg = registration
function sym(x,y,w,h,reg){ doc.selectNone(); doc.addNewRectangle({left:x,top:y,right:x+w,bottom:y+h},0,false,true); doc.setSelectionRect({left:x-5,top:y-5,right:x+w+5,bottom:y+h+5}); var s=doc.convertToSymbol("graphic","S"+(++n),reg||"top left"); doc.selectNone(); return doc.getTimeline().layers[doc.getTimeline().currentLayer].frames[0].elements; }
function el(i){ var L=doc.getTimeline().layers[doc.getTimeline().currentLayer].frames[0].elements; return L[i]; }
function all(){ doc.selectAll(); }
function ask(name,fn){ var r; try{ clean(); r=fn(); r=(r?r+" => ":"")+dump(); }catch(e){ r="ERR "+e; } res.push('"'+name+'": "'+String(r).replace(/["\n\r]/g," ")+'"'); }
function named(k){ for(var i=0;i<k.length;i++) el(i).name=k[i]; }

function R3(v){ return Math.round(v*1000)/1000; }
// a 40x20 symbol registered at its centre, keyed on frames 0 and 10; `change` sets the second key; `how` the tween
function fresh(){ var t=doc.getTimeline(); t.setSelectedLayers(0); t.addNewLayer("L2"); t=doc.getTimeline(); while(t.layerCount>1){ var cur=-1; for (var i=0;i<t.layerCount;i++) if(i!=t.currentLayer){cur=i;break;} t.deleteLayer(cur);} t.setSelectedLayers(0); while(t.layers[0].frameCount>1){t.setSelectedFrames(1,2,true);t.removeFrames();} t.currentFrame=0; return t; }
function tw(name,change,how,n){ n=n||10; var r, o=[]; var at=[0,2,5,8,n]; try{ for (var k=0;k<at.length;k++){ var f=at[k]; var t=fresh();
  sym(100,100,40,20,"center"); t=doc.getTimeline(); t.setSelectedLayers(0); t.insertFrames(n,false,0); t.convertToKeyframes(n,n+1); t.currentFrame=n; change(t.layers[0].frames[n].elements[0],t.layers[0].frames[0].elements[0]);
  t.setSelectedFrames(0,1,true); t.createMotionTween(); if(how) how(t.layers[0].frames[0]); if(f>0&&f<n) t.convertToKeyframes(f,f+1);
  var e=t.layers[0].frames[f].elements[0], m=e.matrix; o.push(f+":"+[R3(m.a),R3(m.b),R3(m.c),R3(m.d),R3(m.tx),R3(m.ty),e.colorMode=="alpha"?e.colorAlphaPercent:100].join(",")); t.setFrameProperty("tweenType","none",0,n); } r=o.join(" ");
 }catch(e){ r="ERR "+e; } res.push('"'+name+'": "'+String(r).replace(/["\n\r]/g," ")+'"'); }
tw("move",function(e){e.x+=100;e.y+=50;});
var es=[-100,-50,50,100]; for (var i=0;i<es.length;i++) (function(v){ tw("move ease "+v,function(e){e.x+=100;},function(fr){fr.tweenEasing=v;}); })(es[i]);
tw("rotate 90",function(e){e.rotation=90;});
tw("rotate 170",function(e){e.rotation=170;});
tw("rotate -170",function(e){e.rotation=-170;});
tw("rotate 90 and move",function(e){e.rotation=90;e.x+=100;});
tw("scale 2",function(e){e.scaleX=2;e.scaleY=2;});
tw("flip",function(e){e.scaleX=-1;});
tw("skew",function(e){e.skewX=40;});
tw("cw 1",function(e){e.x+=100;},function(fr){fr.motionTweenRotate="clockwise";fr.motionTweenRotateTimes=1;});
tw("ccw 2",function(e){e.x+=100;},function(fr){fr.motionTweenRotate="counter-clockwise";fr.motionTweenRotateTimes=2;});
tw("fade",function(e){e.colorMode="alpha";e.colorAlphaPercent=0;});
tw("pivot at left, rotate 90",function(e){e.setTransformationPoint({x:-20,y:0});e.rotation=90;});
tw("pivot at left on both, rotate 90",function(e,z){z.setTransformationPoint({x:-20,y:0});e.setTransformationPoint({x:-20,y:0});e.rotation=90;});
tw("rotated and scaled",function(e){e.scaleX=2;e.rotation=60;e.x+=80;});
doc.close(false);
FLfile.write(OUT,"{\n"+res.join(",\n")+"\n}");
})();
