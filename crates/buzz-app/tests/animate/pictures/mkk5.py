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
gl=lambda b,c,s,x='':f'<GlowFilter blurX="{b}" blurY="{b}" color="{c}" strength="{s}" {x}/>'
bl=lambda x,y:f'<BlurFilter blurX="{x}" blurY="{y}" quality="2"/>'
sh='<DropShadowFilter blurX="10" blurY="10" distance="30" angle="45" color="#003300" strength="1"/>'
adj='<AdjustColorFilter brightness="40" contrast="30" saturation="-60" hue="90"/>'
P=[('',gl(20,'#0000FF',2)),(gl(20,'#0000FF',2),''),('',bl(20,20)),(bl(20,20),''),('',sh),(sh,''),('',adj),(adj,''),(gl(20,'#0000FF',1),bl(12,12)),(gl(20,'#0000FF',1),gl(20,'#0000FF',1)+sh)]
F=lambda f:f'<filters>{f}</filters>' if f else ''
for i,(a,b) in enumerate(P): L.append(tween(f'p{i}',inst('flat',60+(i%5)*160,60+(i//5)*160,'movie clip','','',F(a)),inst('flat',60+(i%5)*160,60+(i//5)*160,'movie clip','','',F(b))))
inc=''.join(f'<Include href="{n}.xml" itemIcon="1" loadImmediate="false" itemID="5b0000{i:02x}-00000001" lastModified="1700000000"/>' for i,n in enumerate(S))
doc=f'<DOMDocument {NS} width="860" height="400" frameRate="24" currentTimeline="1" xflVersion="2.97" creatorInfo="Adobe Animate" platform="Windows" versionInfo="Saved by Animate Windows 23.0" majorVersion="23" buildNumber="1"><symbols>{inc}</symbols><timelines><DOMTimeline name="Scene 1"><layers>{"".join(L)}</layers></DOMTimeline></timelines></DOMDocument>'
z=zipfile.ZipFile('k5/k5.fla','w'); z.writestr('mimetype','application/vnd.adobe.xfl'); z.writestr('DOMDocument.xml',doc)
for i,(n,b) in enumerate(S.items()): z.writestr(f'LIBRARY/{n}.xml',sym(n,b,i))
z.close()
