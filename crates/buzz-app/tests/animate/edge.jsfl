(function(){
var OUT="file:///C|/Users/singh/AppData/Local/Temp/claude/49f6448a5e41956e/2ba8cb21-6d73-4e99-9a80-56d95c240748/scratchpad/an/edge.json";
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
var names=[]; var T=doc.getTimeline(); for (var k in T) names.push(k); res.push('"methods": "'+names.join(" ")+'"');
ask("F6 on key, next is key",12,[0,4,5],function(t){sel(t,4,4);t.convertToKeyframes();});
ask("F6 on key at last frame",6,[0,5],function(t){sel(t,5,5);t.convertToKeyframes();});
ask("F6 twice from last",6,[0],function(t){sel(t,5,5);t.convertToKeyframes();t.convertToKeyframes();});
ask("F7 on blank key",12,[0,4],function(t){sel(t,8,8);t.convertToBlankKeyframes();t.convertToBlankKeyframes();});
ask("F7 on key at last frame",6,[0,5],function(t){sel(t,5,5);t.convertToBlankKeyframes();});
ask("clearKeyframes frame 0",12,[0,4,8],function(t){sel(t,0,0);t.clearKeyframes();});
ask("clearKeyframes 0-2",12,[0,4,8],function(t){sel(t,0,2);t.clearKeyframes();});
ask("clearKeyframes 0-5",12,[0,4,8],function(t){sel(t,0,5);t.clearKeyframes();});
ask("clearFrames last",12,[0,4,8],function(t){sel(t,11,11);t.clearFrames();});
ask("clearFrames to end",12,[0,4,8],function(t){sel(t,6,11);t.clearFrames();});
ask("clearFrames blank span",12,[0,4,8],function(t){sel(t,4,7);t.clearFrames();sel(t,5,5);t.clearFrames();});
ask("removeFrames last",12,[0,4,8],function(t){sel(t,11,11);t.removeFrames();});
ask("removeFrames whole span",12,[0,4,8],function(t){sel(t,4,7);t.removeFrames();});
ask("removeFrames all",12,[0,4,8],function(t){sel(t,0,11);t.removeFrames();});
ask("removeFrames 3-4",12,[0,4,8],function(t){sel(t,3,4);t.removeFrames();});
ask("tween then F6 at end",12,[0],function(t){sel(t,0,0);t.createMotionTween();sel(t,11,11);t.convertToKeyframes();});
ask("tween, F6 in the middle",12,[0,8],function(t){sel(t,0,0);t.createMotionTween();sel(t,4,4);t.convertToKeyframes();});
ask("tween, F7 in the middle",12,[0,8],function(t){sel(t,0,0);t.createMotionTween();sel(t,4,4);t.convertToBlankKeyframes();});
ask("tween, clearFrames middle",12,[0,8],function(t){sel(t,0,0);t.createMotionTween();sel(t,4,4);t.clearFrames();});
ask("tween, remove end key",12,[0,8],function(t){sel(t,0,0);t.createMotionTween();sel(t,8,8);t.clearKeyframes();});
ask("tween, reverse",12,[0,4,8],function(t){sel(t,0,0);t.createMotionTween();sel(t,0,11);t.reverseFrames();});
ask("tween both, reverse",12,[0,4,8],function(t){sel(t,0,5);t.createMotionTween();sel(t,0,11);t.reverseFrames();});
ask("reverse uneven",12,[0,2,9],function(t){sel(t,0,11);t.reverseFrames();});
ask("reverse with blank",12,[0,4,8],function(t){sel(t,4,7);t.clearFrames();sel(t,0,11);t.reverseFrames();});
ask("tween, insertFrames",12,[0,8],function(t){sel(t,0,0);t.createMotionTween();sel(t,3,5);t.insertFrames();});
ask("tween, removeFrames 0-1",12,[0,8],function(t){sel(t,0,0);t.createMotionTween();sel(t,0,1);t.removeFrames();});
ask("tween, copy paste",12,[0,4,8],function(t){sel(t,0,0);t.createMotionTween();sel(t,0,4);t.copyFrames();sel(t,9,9);t.pasteFrames();});
ask("paste past end",6,[0,3],function(t){sel(t,0,5);t.copyFrames();t.setSelectedFrames(9,10,true);t.pasteFrames();});
ask("tween again removes?",12,[0,8],function(t){sel(t,0,0);t.createMotionTween();t.createMotionTween();});
ask("clear tween",12,[0,8],function(t){sel(t,0,0);t.createMotionTween();t.setFrameProperty("tweenType","none");});
ask("paste overwrite",12,[0,4,8],function(t){sel(t,0,4);t.copyFrames();sel(t,6,6);fl.runMenuCommand?t.pasteFrames(6,7):0;});
doc.close(false);
FLfile.write(OUT,"{\n"+res.join(",\n")+"\n}");
})();
