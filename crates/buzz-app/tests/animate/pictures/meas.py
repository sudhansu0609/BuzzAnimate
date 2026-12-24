# meas.py layer ourlayer f1,f2.. : box of one layer drawn alone, both programs
import sys,subprocess,os,glob
from PIL import Image
S='C:/Users/singh/AppData/Local/Temp/claude/49f6448a5e41956e/2ba8cb21-6d73-4e99-9a80-56d95c240748/scratchpad/an/'; lay,our,fs=sys.argv[1:4]; fl=fs.split(',')
js='''(function(){ var D="file:///%s"; var o=[],doc=null;
try{ for (var i=0;i<fl.documents.length;i++) if (String(fl.documents[i].pathURI||"").indexOf("scratchpad/an/film.fla")>=0) doc=fl.documents[i];
if(!doc) doc=fl.openDocument(D+"film.fla"); doc.exitEditMode(); var t=doc.timelines[0], was=[], F=[%s];
for (var i=0;i<t.layerCount;i++) was.push(t.layers[i].visible);
for (var i=1;i<t.layerCount;i++) t.layers[i].visible=(t.layers[i].name=="%s");
for (var k=0;k<F.length;k++){ t.currentFrame=F[k]; o.push(doc.exportPNG(D+"seq/m_a_"+F[k]+".png",true,true)); }
for (var i=1;i<t.layerCount;i++) t.layers[i].visible=was[i];
}catch(e){o.push("ERR "+e+" "+e.lineNumber);} FLfile.write(D+"solo.txt",o.join(" ")); })();'''%(S.replace('C:','C|'),fs,lay)
open(S+'solo.jsfl','w').write(js); W=lambda p:p.replace('/','\\')
subprocess.run(['powershell','-ExecutionPolicy','Bypass','-File',S+'run.ps1','-jsfl',W(S+'solo.jsfl'),'-out',W(S+'solo.txt'),'-wait','60'],stdout=subprocess.DEVNULL); print(open(S+'solo.txt').read())
exe='B:/youtubeProjects/Buzzcaf_Media/BuzzAnimate/target/debug/deps/buzz_app-728122ca21b79ce6.exe'
e=dict(os.environ,BUZZ_FLA_ONLY=our,BUZZ_FLA_SHOTS=f'{S}film.fla|{S}seq|{fs}',BUZZANIMATE_RECOVERY=S+'../recovery'); subprocess.run([exe,'fla_frames','--ignored'],env=e,cwd='B:/youtubeProjects/Buzzcaf_Media/BuzzAnimate/crates/buzz-app',stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
def box(p):
    im=Image.open(p).convert('RGBA'); import numpy as np; a=np.asarray(im).astype(int); bg=a[0,0]; m=(abs(a-bg).max(2)>40); ys,xs=m.nonzero(); return (xs.min(),ys.min(),xs.max(),ys.max()) if len(xs) else None
for f in fl: print(f,'animate',tuple(map(int,box(S+f'seq/m_a_{f}.png') or ())),'ours',tuple(map(int,box(S+f'seq/here_{f}.png') or ())))
