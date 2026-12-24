# other.py <dir> <film.fla> [f1,f2,..] : a film's frames in both programs, compared
import sys,subprocess,os,math
from PIL import Image,ImageChops
d,film=sys.argv[1:3]; S='C:/Users/singh/AppData/Local/Temp/claude/49f6448a5e41956e/2ba8cb21-6d73-4e99-9a80-56d95c240748/scratchpad/an/'+d+'/'; A=S+'../'
fs=sys.argv[3] if len(sys.argv)>3 else ''; W=lambda p:p.replace('/','\\').replace('\\..\\..','..') 
js='''(function(){ var D="file:///%s"; var o=[],doc=null;
try{ for (var i=0;i<fl.documents.length;i++) if (String(fl.documents[i].pathURI||"").indexOf("scratchpad/an/%s/%s")>=0) doc=fl.documents[i];
if(!doc) doc=fl.openDocument(D+"%s"); doc.exitEditMode(); var t=doc.timelines[0], F=[%s]; if(!F.length){ for (var k=1;k<=8;k++) F.push(Math.floor(t.frameCount*k/9)); }
for (var k=0;k<F.length;k++){ t.currentFrame=F[k]; doc.exportPNG(D+"anim_"+F[k]+".png",true,true); }
o.push(F.join(","));
}catch(e){o.push("ERR "+e+" "+e.lineNumber);} FLfile.write(D+"out.txt",o.join(" ")); })();'''%(S.replace('C:','C|'),d,film,film,fs)
if '--ours' not in sys.argv:
    open(S+'go.jsfl','w').write(js); 
    if os.path.exists(S+'out.txt'): os.remove(S+'out.txt')
    p=lambda n:n.replace('/','\\')
    subprocess.run(['powershell','-ExecutionPolicy','Bypass','-File',A+'run.ps1','-jsfl',p(S+'go.jsfl'),'-out',p(S+'out.txt'),'-wait','240'],stdout=subprocess.DEVNULL)
out=open(S+'out.txt').read(); print(out)
exe='B:/youtubeProjects/Buzzcaf_Media/BuzzAnimate/target/debug/deps/buzz_app-728122ca21b79ce6.exe'
e=dict(os.environ,BUZZ_FLA_SHOTS=f'{S}{film}|{S}|{out.strip()}',BUZZANIMATE_RECOVERY=S+'../../recovery'); r=subprocess.run([exe,'fla_frames','--ignored'],env=e,cwd='B:/youtubeProjects/Buzzcaf_Media/BuzzAnimate/crates/buzz-app',capture_output=True,text=True); print(*[l for l in r.stdout.splitlines() if 'panick' in l or 'FAILED' in l][:3])
fl=out.strip().split(','); O=Image.new('RGB',(3*480,len(fl)*270))
for i,f in enumerate(fl):
    try: a=Image.open(S+f'anim_{f}.png').convert('RGBA'); b=Image.open(S+f'here_{f}.png').convert('RGB')
    except Exception as x: print(f,x); continue
    a=Image.alpha_composite(Image.new('RGBA',a.size,'white'),a).convert('RGB')
    if a.size!=b.size: print(a.size,b.size); a=a.resize(b.size)
    D=ImageChops.difference(a,b); h=D.convert('L').histogram(); n=sum(h); mse=sum(v*k*k for k,v in enumerate(h))/n
    print(f,'%.1f dB'%(10*math.log10(65025/max(mse,1e-9))),'%.2f%% clearly different'%(sum(h[40:])/n*100))
    for j,im in enumerate((a,b,D.point(lambda v:min(255,v*3)))): O.paste(im.resize((480,270)),(j*480,i*270))
O.save(S+'compare.png')
