# solo.py frame layer [layer...] : draw these layers alone in both programs, side by side in solo.png
import sys,subprocess,os
from PIL import Image
S='C:/Users/singh/AppData/Local/Temp/claude/49f6448a5e41956e/2ba8cb21-6d73-4e99-9a80-56d95c240748/scratchpad/an/'; f=sys.argv[1]; ls=sys.argv[2:]
js='''(function(){ var D="file:///%s"; var o=[],doc=null;
try{ for (var i=0;i<fl.documents.length;i++) if (String(fl.documents[i].pathURI||"").indexOf("scratchpad/an/film.fla")>=0) doc=fl.documents[i];
if(!doc) doc=fl.openDocument(D+"film.fla"); doc.exitEditMode(); var t=doc.timelines[0], was=[], keep=%s;
for (var i=0;i<t.layerCount;i++) was.push(t.layers[i].visible);
t.currentFrame=%s;
for (var k=0;k<keep.length;k++){ for (var i=1;i<t.layerCount;i++) t.layers[i].visible=(t.layers[i].name==keep[k]); o.push(doc.exportPNG(D+"seq/solo_a_"+k+".png",true,true)); }
for (var i=1;i<t.layerCount;i++) t.layers[i].visible=was[i];
}catch(e){o.push("ERR "+e+" "+e.lineNumber);} FLfile.write(D+"solo.txt",o.join(" ")); })();'''%(S.replace('C:','C|'),'["'+'","'.join(ls)+'"]',f)
open(S+'solo.jsfl','w').write(js)
W=lambda p:p.replace('/','\\')
subprocess.run(['powershell','-ExecutionPolicy','Bypass','-File',S+'run.ps1','-jsfl',W(S+'solo.jsfl'),'-out',W(S+'solo.txt'),'-wait','60'],stdout=subprocess.DEVNULL); print(open(S+'solo.txt').read())
import glob
exe=max(glob.glob('B:/youtubeProjects/Buzzcaf_Media/BuzzAnimate/target/debug/deps/buzz_app-*.exe'),key=os.path.getmtime)
pics=[]
for k,l in enumerate(ls):
    e=dict(os.environ,BUZZ_FLA_ONLY=l,BUZZ_FLA_SHOTS=f'{S}film.fla|{S}seq|{f}',BUZZANIMATE_RECOVERY=S+'../recovery'); subprocess.run([exe,'fla_frames','--ignored'],env=e,cwd='B:/youtubeProjects/Buzzcaf_Media/BuzzAnimate/crates/buzz-app',stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
    pics+=[(S+f'seq/solo_a_{k}.png')]; os.replace(S+f'seq/here_{f}.png',S+f'seq/solo_b_{k}.png'); pics+=[S+f'seq/solo_b_{k}.png']
O=Image.new('RGB',(1500,425*len(ls)))
for i,p in enumerate(pics):
    a=Image.open(p).convert('RGBA'); O.paste(Image.alpha_composite(Image.new('RGBA',a.size,'white'),a).convert('RGB').resize((745,420)),((i%2)*750,(i//2)*425))
O.save(S+'solo.png')
