import math,zipfile
src=open('mkh.py').read(); exec(src[:src.index("S={'A'")])
def inst(n,x,y,kind='graphic',attrs='',color='',filt='',m=(1,0,0,1),p=(0,0)):
    return f'<DOMSymbolInstance libraryItemName="{n}" symbolType="{kind}" {attrs}><matrix><Matrix a="{m[0]}" b="{m[1]}" c="{m[2]}" d="{m[3]}" tx="{x}" ty="{y}"/></matrix><transformationPoint><Point x="{p[0]}" y="{p[1]}"/></transformationPoint>{color}{filt}</DOMSymbolInstance>'
def fr(i,d,body,attrs='',extra=''): return f'<DOMFrame index="{i}" duration="{d}" keyMode="{22017 if "tween" in attrs else 9728}" {attrs}>{extra}<elements>{body}</elements></DOMFrame>'
def layer(n,frames,attrs=''): return f'<DOMLayer name="{n}" color="#4FFF4F" {attrs}><frames>{frames}</frames></DOMLayer>'
T='tweenType="motion" motionTweenSnap="true"'
def tween(n,a,b,attrs=T,extra='',la=''): return layer(n,fr(0,30,a,attrs,extra)+fr(30,6,b),la)
H=["#E53935","#FB8C00","#FDD835","#7CB342","#00897B","#1E88E5","#3949AB","#8E24AA","#D81B60","#6D4C41"]
def sym(n,frames,i): return f'<DOMSymbolItem {NS} name="{n}" itemID="5b0000{i:02x}-00000001" symbolType="graphic" lastModified="1700000000"><timeline><DOMTimeline name="{n}"><layers>{layer("a",frames)}</layers></DOMTimeline></timeline></DOMSymbolItem>'
two=rect('#C05030',0,0,60,40)
S={'clock':''.join(fr(i,1,rect(c,0,0,20+i*8,40)) for i,c in enumerate(H)),'flat':fr(0,1,two+inst('dot',20,10,'graphic','loop="loop"')),'dot':fr(0,1,rect('#3070C0',0,0,20,20))}
L=[]
n=0
for l in ['loop','play once','single frame','loop reverse','play once reverse']:
    for a,b in ((6,3),(3,6),(2,30),(8,8),(5,0)):
        L.append(layer(f'r{n}',fr(0,36,inst('clock',30+(n%5)*120,30+(n//5)*60,'graphic',f'loop="{l}" firstFrame="{a}" lastFrame="{b}"')))); n+=1
inc=''.join(f'<Include href="{n}.xml" itemIcon="1" loadImmediate="false" itemID="5b0000{i:02x}-00000001" lastModified="1700000000"/>' for i,n in enumerate(S))
doc=f'<DOMDocument {NS} width="640" height="340" frameRate="24" currentTimeline="1" xflVersion="2.97" creatorInfo="Adobe Animate" platform="Windows" versionInfo="Saved by Animate Windows 23.0" majorVersion="23" buildNumber="1"><symbols>{inc}</symbols><timelines><DOMTimeline name="Scene 1"><layers>{"".join(L)}</layers></DOMTimeline></timelines></DOMDocument>'
z=zipfile.ZipFile('k6/k6.fla','w'); z.writestr('mimetype','application/vnd.adobe.xfl'); z.writestr('DOMDocument.xml',doc)
for i,(n,b) in enumerate(S.items()): z.writestr(f'LIBRARY/{n}.xml',sym(n,b,i))
z.close()
