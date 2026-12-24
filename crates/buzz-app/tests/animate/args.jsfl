(function(){
var OUT="file:///C|/Users/singh/AppData/Local/Temp/claude/49f6448a5e41956e/2ba8cb21-6d73-4e99-9a80-56d95c240748/scratchpad/an/args.json";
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
two("F6 at 4, A has key",[0,4],[0],function(t){t.currentFrame=4;t.setSelectedFrames([0,4,5,1,4,5],true);t.convertToKeyframes();});
two("F7 at 4, A has key",[0,4],[0],function(t){t.currentFrame=4;t.setSelectedFrames([0,4,5,1,4,5],true);t.convertToBlankKeyframes();});
two("F5 at 2 both",[0,4],[0],function(t){t.currentFrame=2;t.setSelectedFrames([0,2,3,1,2,3],true);t.insertFrames();});
two("remove 3-4 both",[0,4],[0],function(t){t.currentFrame=3;t.setSelectedFrames([0,3,5,1,3,5],true);t.removeFrames();});
two("reverse both",[0,4],[0,2,6],function(t){t.setSelectedFrames([0,0,10,1,0,10],true);t.reverseFrames();});
two("copy both paste 7",[0,4],[0,2,6],function(t){t.setSelectedFrames([0,0,3,1,0,3],true);t.copyFrames();t.setSelectedFrames([0,7,8,1,7,8],true);t.pasteFrames();});
two("copy one paste on both",[0,4],[0],function(t){t.setSelectedLayers(1);t.setSelectedFrames(4,5,true);t.copyFrames();t.setSelectedFrames([0,7,8,1,7,8],true);t.pasteFrames();});
ask("insertKeyframe(4) on key",12,[0,4,8],function(t){sel(t,0,0);t.insertKeyframe(4);});
ask("insertKeyframe(6)",12,[0,4,8],function(t){sel(t,0,0);t.insertKeyframe(6);});
ask("insertKeyframe(20)",12,[0,4,8],function(t){sel(t,0,0);t.insertKeyframe(20);});
ask("insertBlankKeyframe(4) on key",12,[0,4,8],function(t){sel(t,0,0);t.insertBlankKeyframe(4);});
ask("insertBlankKeyframe(6)",12,[0,4,8],function(t){sel(t,0,0);t.insertBlankKeyframe(6);});
ask("insertFrames(3)",12,[0,4,8],function(t){sel(t,2,2);t.insertFrames(3);});
ask("insertFrames(3,false,5)",12,[0,4,8],function(t){sel(t,0,0);t.insertFrames(3,false,5);});
ask("insertFrames(3,false,4)",12,[0,4,8],function(t){sel(t,0,0);t.insertFrames(3,false,4);});
ask("insertFrames(3,false,11)",12,[0,4,8],function(t){sel(t,0,0);t.insertFrames(3,false,11);});
ask("removeFrames(4)",12,[0,4,8],function(t){sel(t,0,0);t.removeFrames(4);});
ask("removeFrames(3,6)",12,[0,4,8],function(t){sel(t,0,0);t.removeFrames(3,6);});
ask("clearKeyframes(4)",12,[0,4,8],function(t){sel(t,0,0);t.clearKeyframes(4);});
ask("clearKeyframes(4,9)",12,[0,4,8],function(t){sel(t,0,0);t.clearKeyframes(4,9);});
ask("clearFrames(5)",12,[0,4,8],function(t){sel(t,0,0);t.clearFrames(5);});
ask("clearFrames(3,6)",12,[0,4,8],function(t){sel(t,0,0);t.clearFrames(3,6);});
ask("convertToKeyframes(2,6)",12,[0,4,8],function(t){sel(t,0,0);t.convertToKeyframes(2,6);});
ask("convertToBlankKeyframes(2,6)",12,[0,4,8],function(t){sel(t,0,0);t.convertToBlankKeyframes(2,6);});
ask("reverseFrames(0,12)",12,[0,4,8],function(t){sel(t,0,0);t.reverseFrames(0,12);});
ask("copyFrames(4,6) pasteFrames(9)",12,[0,4,8],function(t){sel(t,0,0);t.copyFrames(4,6);t.pasteFrames(9);});
ask("pasteFrames(1,5)",12,[0,4,8],function(t){sel(t,0,0);t.copyFrames(8,9);t.pasteFrames(1,5);});
ask("createMotionTween(0,8)",12,[0,4,8],function(t){sel(t,0,0);t.createMotionTween(0,8);});
ask("setFrameProperty tween classic",12,[0,4,8],function(t){sel(t,4,4);t.setFrameProperty("tweenType","motion");});
var m=["insertFrames","pasteAndOverwriteFrames","pasteMotion","copyMotion","distributeToKeyframes","splitAudio","moveFrames","duplicateFrames","convertToKeyframes","insertKeyframe","selectAllFrames","setLayerProperty"]; var h=[]; for(var i=0;i<m.length;i++) h.push(m[i]+"="+(typeof doc.getTimeline()[m[i]])); res.push('"has": "'+h.join(" ")+'"');
doc.close(false);
FLfile.write(OUT,"{\n"+res.join(",\n")+"\n}");
})();
