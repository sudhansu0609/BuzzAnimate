(function(){
var OUT="file:///C|/Users/singh/AppData/Local/Temp/claude/49f6448a5e41956e/2ba8cb21-6d73-4e99-9a80-56d95c240748/scratchpad/an/layers.json";
var res=[], doc=fl.createDocument("timeline");
function reset(){
  var t=doc.getTimeline();
  // one fresh layer, the old one deleted
  t.addNewLayer("A"); 
  for (var i=t.layerCount-1;i>=0;i--) if (t.layers[i].name!="A"||i!=t.currentLayer) { if (t.layerCount>1) t.deleteLayer(i); }
  t=doc.getTimeline(); t.setSelectedLayers(0);
  if (t.frameCount>1) t.removeFrames(1,t.frameCount-1);
  t.currentFrame=0; doc.addNewRectangle({left:0,top:0,right:10,bottom:10},0,false,true);
  t.insertFrames(29,false,0);
  for (var k=1;k<=2;k++){ var f=k*10; t.setSelectedFrames(f,f,true); t.insertBlankKeyframe(f); t.currentFrame=f; doc.addNewRectangle({left:100*k,top:0,right:100*k+10,bottom:10},0,false,true); }
  doc.selectNone();
}
function dump(){
  var L=doc.getTimeline().layers[0], o=[];
  for (var f=0;f<L.frameCount;f++){ var fr=L.frames[f]; if(!fr){o.push("?");continue;}
    var e=fr.elements; var c=e.length?String(Math.round(e[0].left/10)*10):"_"; if(e.length>1)c+="x"+e.length;
    o.push((fr.startFrame==f?"*":"")+c+(fr.tweenType!="none"?"~"+fr.tweenType.charAt(0):"")); }
  return o.join(" ");
}

// every question starts from a layer built from nothing, exactly n frames
function build(n,keys){
  var t=doc.getTimeline(); t.addNewLayer("A"); 
  while (doc.getTimeline().layerCount>1){ t=doc.getTimeline(); var cur=-1; for (var i=0;i<t.layerCount;i++) if(i!=t.currentLayer){cur=i;break;} t.deleteLayer(cur);} 
  t=doc.getTimeline(); t.setSelectedLayers(0); 
  while(t.layers[0].frameCount>1){ t.setSelectedFrames(1,2,true); t.removeFrames(); }
  t.currentFrame=0; while(t.layers[0].frameCount<n){ t.setSelectedFrames(0,1,true); t.insertFrames(); }
  for (var k=0;k<keys.length;k++){ var f=keys[k]; if(f>0){ t.setSelectedFrames(f,f+1,true); t.convertToBlankKeyframes(); } t.currentFrame=f; doc.addNewRectangle({left:100*k,top:0,right:100*k+10,bottom:10},0,false,true);} doc.selectNone();
  return t;
}
function ask(name,n,keys,fn){ var r; try{ var t=build(n,keys); var s0=dump(); fn(t); r=s0+" => "+dump()+" | sel "+doc.getTimeline().getSelectedFrames().join(",")+" at "+doc.getTimeline().currentFrame;}catch(e){r="ERR "+e;} res.push('"'+name+'": "'+String(r).replace(/["\n\r]/g," ")+'"'); }
function sel(t,a,b){ t.setSelectedLayers(0); t.currentFrame=a; t.setSelectedFrames(a,b+1,true); }

function dump2(){ var o=[],t=doc.getTimeline(); for (var l=0;l<t.layerCount;l++){ var L=t.layers[l]; var r=[]; for (var f=0;f<L.frameCount;f++){var fr=L.frames[f];var e=fr.elements; r.push((fr.startFrame==f?"*":"")+(e.length?String(Math.round(e[0].left/10)*10):"_"));} o.push(L.name+": "+r.join(" ")); } return o.join(" // "); }
function two(name,k1,k2,fn){ var r; try{ var t=build(10,k1); t.addNewLayer("B"); t=doc.getTimeline(); t.setSelectedLayers(0); for (var k=0;k<k2.length;k++){ var f=k2[k]; if(f>0){t.setSelectedFrames(f,f+1,true);t.convertToBlankKeyframes();} t.currentFrame=f; doc.addNewRectangle({left:500+100*k,top:0,right:510+100*k,bottom:10},0,false,true);} doc.selectNone(); var s0=dump2(); fn(t); r=s0+" => "+dump2()+" | sel "+doc.getTimeline().getSelectedFrames().join(",")+" at "+doc.getTimeline().currentFrame;}catch(e){r="ERR "+e;} res.push('"2 layers: '+name+'": "'+String(r).replace(/["\n\r]/g," ")+'"'); }

function g(t){ return " <"+t.getSelectedFrames().join(",")+"|"+t.getSelectedLayers().join(",")+"@"+t.currentFrame+">"; }
var note="";
function T2(name,fn){ note=""; two(name,[0,4],[0,2,6],function(t){fn(t);}); var i=res.length-1; res[i]=res[i].slice(0,-1)+note+'"'; }
T2("select layers then frames",function(t){t.setSelectedLayers(0);note+=g(t);t.setSelectedLayers(1);note+=g(t);t.setSelectedFrames(3,5);note+=g(t);t.setSelectedLayers(0);note+=g(t);t.setSelectedLayers([0,1]);note+=g(t);t.setSelectedFrames(2,4);note+=g(t);t.currentFrame=7;note+=g(t);});
T2("insertFrames default",function(t){t.setSelectedLayers(0);t.setSelectedFrames(1,2,true);t.insertFrames(2);});
T2("insertFrames no args two layers picked",function(t){t.setSelectedLayers([0,1]);t.setSelectedFrames([0,1,2,1,1,2],true);t.insertFrames();});
T2("insertFrames(2,true)",function(t){t.setSelectedLayers(0);t.setSelectedFrames(1,2,true);t.insertFrames(2,true);});
T2("insertFrames(2,true,5)",function(t){t.setSelectedLayers(0);t.setSelectedFrames(1,2,true);t.insertFrames(2,true,5);});
T2("insertKeyframe(5) two layers",function(t){t.setSelectedLayers([0,1]);t.insertKeyframe(5);});
T2("insertKeyframe(4) two layers",function(t){t.setSelectedLayers([0,1]);t.insertKeyframe(4);});
T2("insertKeyframe(4) one layer after other's frames",function(t){t.setSelectedLayers(1);t.setSelectedFrames(2,3,true);t.setSelectedLayers(0);t.insertKeyframe(4);});
T2("removeFrames(3,5) two layers",function(t){t.setSelectedLayers([0,1]);t.removeFrames(3,5);});
T2("clearKeyframes after setSelectedLayers",function(t){t.setSelectedLayers(0);t.clearKeyframes(2);});
T2("setSelectedFrames not replacing",function(t){t.setSelectedFrames([0,1,2],true);t.setSelectedFrames([1,3,4],false);note+=g(t);});
T2("createMotionTween after layers",function(t){t.setSelectedLayers(0);t.currentFrame=3;t.setSelectedFrames(3,3);note+=g(t);t.createMotionTween();note+=" tw "+t.layers[0].frames[3].tweenType;});
T2("setFrameProperty range",function(t){t.setSelectedLayers(0);t.setFrameProperty("tweenType","motion",0,7);note+=" "+t.layers[0].frames[0].tweenType+" "+t.layers[0].frames[3].tweenType+" "+t.layers[0].frames[7].tweenType+" get "+t.getFrameProperty("tweenType",0,1);});
T2("tween, then add key via insertKeyframe",function(t){t.setSelectedLayers(0);t.setSelectedFrames(6,7,true);t.createMotionTween();t.insertKeyframe(9);note+=" "+t.layers[0].frames[6].tweenType+" "+t.layers[0].frames[9].tweenType;});
T2("addNewLayer selection",function(t){t.setSelectedLayers(1);var i=t.addNewLayer("N");note+=" idx "+i+g(t);});
T2("selectAllFrames",function(t){t.setSelectedLayers(0);t.selectAllFrames();note+=g(t);});
T2("element after key",function(t){t.setSelectedLayers(0);t.insertKeyframe(4);var e=t.layers[0].frames[4].elements[0];e.x+=50;note+=" at4 "+Math.round(t.layers[0].frames[4].elements[0].left)+" at2 "+Math.round(t.layers[0].frames[2].elements[0].left);});
doc.close(false);
FLfile.write(OUT,"{\n"+res.join(",\n")+"\n}");
})();
