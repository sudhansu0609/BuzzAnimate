(function(){
var OUT="OUTPUT_FILE";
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
var sels=[[5,5],[10,10],[5,14],[10,19],[0,29],[29,29]];
var ops={
 insertFrames:function(t){t.insertFrames();},
 removeFrames:function(t){t.removeFrames();},
 convertToKeyframes:function(t){t.convertToKeyframes();},
 convertToBlankKeyframes:function(t){t.convertToBlankKeyframes();},
 insertKeyframe:function(t){t.insertKeyframe();},
 insertBlankKeyframe:function(t){t.insertBlankKeyframe();},
 clearKeyframes:function(t){t.clearKeyframes();},
 clearFrames:function(t){t.clearFrames();},
 reverseFrames:function(t){t.reverseFrames();},
 cutFrames:function(t){t.cutFrames();},
 copyPasteAt25:function(t){t.copyFrames(); t.setSelectedFrames(25,25,true); t.pasteFrames();},
 copyPasteAt3:function(t){t.copyFrames(); t.setSelectedFrames(3,3,true); t.pasteFrames();},
 copyPasteOver3to8:function(t){t.copyFrames(); t.setSelectedFrames(3,8,true); t.pasteFrames();},
 classicTween:function(t){t.createMotionTween();},
 deleteContent:function(t){ if(doc.selection.length) doc.deleteSelection(); }
};
reset(); res.push('"start": "'+dump()+'"');
for (var n in ops) for (var s=0;s<sels.length;s++){
  var r; try{ reset(); var t=doc.getTimeline(); t.setSelectedLayers(0); t.currentFrame=sels[s][0]; t.setSelectedFrames(sels[s][0],sels[s][1]+(sels[s][1]>sels[s][0]?1:0),true);
    var before=t.getSelectedFrames().join(","); ops[n](t); r=dump()+" | sel "+before+" -> "+doc.getTimeline().getSelectedFrames().join(",")+" at "+doc.getTimeline().currentFrame; }catch(e){ r="ERR "+e; }
  res.push('"'+n+' '+sels[s].join("-")+'": "'+String(r).replace(/["\n\r]/g," ")+'"');
}
doc.close(false);
FLfile.write(OUT,"{\n"+res.join(",\n")+"\n}");
})();
