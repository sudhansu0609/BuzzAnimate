(function(){
var OUT="file:///C|/Users/singh/AppData/Local/Temp/claude/49f6448a5e41956e/2ba8cb21-6d73-4e99-9a80-56d95c240748/scratchpad/an/objects.json";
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
var regs=["top left","top center","center","bottom right"];
for (var i=0;i<regs.length;i++) (function(g){ ask("convert "+g,function(){ sym(100,100,40,20,g); }); })(regs[i]);
ask("convert two",function(){ sym(100,100,40,20); sym(200,150,30,30); all(); doc.convertToSymbol("graphic","T"+(++n),"center"); });
ask("rotate 90",function(){ sym(100,100,40,20); all(); doc.rotateSelection(90); });
ask("rotate 30",function(){ sym(100,100,40,20); all(); doc.rotateSelection(30); });
ask("rotate two 90",function(){ sym(100,100,40,20); sym(200,150,30,30); all(); doc.rotateSelection(90); });
ask("scale -1 1",function(){ sym(100,100,40,20); all(); doc.scaleSelection(-1,1); });
ask("scale 2 1",function(){ sym(100,100,40,20); all(); doc.scaleSelection(2,1); });
ask("scale two 2",function(){ sym(100,100,40,20); sym(200,150,30,30); all(); doc.scaleSelection(2,2); });
ask("scale two -1 1",function(){ sym(100,100,40,20); sym(200,150,30,30); all(); doc.scaleSelection(-1,1); });
ask("pivot then rotate",function(){ sym(100,100,40,20); var e=el(0); e.setTransformationPoint({x:0,y:0}); all(); doc.rotateSelection(90); });
ask("pivot then flip",function(){ sym(100,100,40,20); var e=el(0); e.setTransformationPoint({x:0,y:0}); all(); doc.scaleSelection(-1,1); });
ask("width setter",function(){ sym(100,100,40,20); el(0).width=80; });
ask("scaleX setter",function(){ sym(100,100,40,20); el(0).scaleX=2; });
ask("rotation setter",function(){ sym(100,100,40,20); el(0).rotation=90; });
ask("skewX setter",function(){ sym(100,100,40,20); el(0).skewX=30; });
ask("x setter",function(){ sym(100,100,40,20,"center"); el(0).x=300; });
ask("group two",function(){ sym(100,100,40,20); sym(200,150,30,30); named(["a","b"]); all(); doc.group(); });
ask("group ungroup",function(){ sym(100,100,40,20); sym(200,150,30,30); named(["a","b"]); all(); doc.group(); doc.unGroup(); });
ask("group rotate ungroup",function(){ sym(100,100,40,20); sym(200,150,30,30); named(["a","b"]); all(); doc.group(); doc.rotateSelection(90); doc.unGroup(); });
ask("break apart symbol of symbols",function(){ sym(100,100,40,20); sym(200,150,30,30); named(["a","b"]); all(); doc.convertToSymbol("graphic","T"+(++n),"top left"); doc.rotateSelection(90); doc.breakApart(); });
ask("duplicate",function(){ sym(100,100,40,20); all(); doc.duplicateSelection(); });
ask("duplicate twice",function(){ sym(100,100,40,20); all(); doc.duplicateSelection(); doc.duplicateSelection(); });
ask("copy paste in place",function(){ sym(100,100,40,20); all(); doc.clipCopy(); doc.clipPaste(true); });
function three(){ sym(100,100,40,20); sym(200,150,30,30); sym(300,90,20,60); named(["a","b","c"]); }
var orders=["back","backward","forward","front"];
for (var j=0;j<orders.length;j++) (function(o){ ask("arrange b "+o,function(){ three(); doc.selectNone(); doc.selection=[el(1)]; doc.arrange(o); }); })(orders[j]);
ask("arrange a forward",function(){ three(); doc.selectNone(); doc.selection=[el(0)]; doc.arrange("forward"); });
ask("arrange a+b front",function(){ three(); doc.selectNone(); doc.selection=[el(0),el(1)]; doc.arrange("front"); });
ask("arrange a+c forward",function(){ three(); doc.selectNone(); doc.selection=[el(0),el(2)]; doc.arrange("backward"); });
var al=["left","right","top","bottom","vertical center","horizontal center"];
for (var j=0;j<al.length;j++) (function(o){ ask("align "+o,function(){ three(); all(); doc.align(o,false); }); ask("align stage "+o,function(){ three(); all(); doc.align(o,true); }); })(al[j]);
var di=["left edge","horizontal center","right edge","top edge","vertical center","bottom edge"];
for (var j=0;j<di.length;j++) (function(o){ ask("distribute "+o,function(){ three(); all(); doc.distribute(o,false); }); })(di[j]);
ask("space horizontal",function(){ three(); all(); doc.space("horizontal",false); });
ask("space vertical",function(){ three(); all(); doc.space("vertical",false); });
ask("match width",function(){ three(); all(); doc.match(true,false,false); });
ask("match height",function(){ three(); all(); doc.match(false,true,false); });
ask("distribute to layers",function(){ three(); all(); doc.distributeToLayers(); });
ask("swap",function(){ sym(100,100,40,20); sym(300,100,10,10); doc.selection=[el(0)]; doc.swapElement("S"+n); });
ask("swap center reg",function(){ sym(100,100,40,20,"center"); sym(300,100,10,10); doc.selection=[el(0)]; doc.swapElement("S"+n); });
ask("nudge",function(){ sym(100,100,40,20); all(); doc.moveSelectionBy({x:3,y:-2}); });
ask("two rects overlap",function(){ doc.addNewRectangle({left:0,top:0,right:50,bottom:50},0,false,true); doc.addNewRectangle({left:25,top:25,right:80,bottom:80},0,false,true); });
ask("rect stroke fill",function(){ doc.addNewRectangle({left:0,top:0,right:50,bottom:50},0,false,false); });
ask("oval",function(){ doc.addNewOval({left:0,top:0,right:50,bottom:30},false,true); });
doc.close(false);
FLfile.write(OUT,"{\n"+res.join(",\n")+"\n}");
})();
