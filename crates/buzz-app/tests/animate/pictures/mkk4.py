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
loops=['loop','play once','single frame','loop reverse','play once reverse']
for r,ff in enumerate((0,3,7)):
    for i,l in enumerate(loops): L.append(layer(f'l{r}{i}',fr(0,36,inst('clock',30+i*120,30+r*60,'graphic',f'loop="{l}" firstFrame="{ff}"'))))
L.append(layer('range',fr(0,36,inst('clock',640,30,'graphic','loop="loop" firstFrame="2" lastFrame="5"'))))
L.append(layer('range2',fr(0,36,inst('clock',640,90,'graphic','loop="loop reverse" firstFrame="6" lastFrame="3"'))))
L.append(layer('range3',fr(0,36,inst('clock',640,150,'graphic','loop="play once" firstFrame="4" lastFrame="8"'))))
C=['brightness="0.5"','brightness="-0.5"','tintMultiplier="0.5" tintColor="#00FF00"','alphaMultiplier="0.4"','alphaMultiplier="0.8" redMultiplier="0.5" greenMultiplier="1" blueMultiplier="0.2" alphaOffset="20" redOffset="60" greenOffset="-40" blueOffset="100"','redMultiplier="-1" greenMultiplier="-1" blueMultiplier="-1" redOffset="255" greenOffset="255" blueOffset="255"']
g='loop="loop"'
for i,c in enumerate(C):
    col=f'<color><Color {c}/></color>'
    L.append(layer(f'c{i}',fr(0,36,inst('flat',30+i*90,220,'graphic',g,col))))
    L.append(tween(f'ct{i}',inst('flat',30+i*90,290,'graphic',g),inst('flat',30+i*90,290,'graphic',g,col)))
gl=lambda b,c,s:f'<filters><GlowFilter blurX="{b}" blurY="{b}" color="{c}" strength="{s}"/></filters>'
bl=lambda x,y:f'<filters><BlurFilter blurX="{x}" blurY="{y}" quality="2"/></filters>'
L.append(tween('ftw',inst('flat',60,390,'movie clip','','',gl(4,'#FF0000',1)),inst('flat',60,390,'movie clip','','',gl(30,'#0000FF',2))))
L.append(tween('btw',inst('flat',200,390,'movie clip','','',bl(0,0)),inst('flat',330,390,'movie clip','','',bl(24,6))))
L.append(tween('fadein',inst('flat',60,470,'movie clip'),inst('flat',160,470,'movie clip','','',gl(20,'#0000FF',2))))
L.append(tween('flip',inst('flat',460,390,'graphic',g),inst('flat',560,390,'graphic',g,m=(-1.5,0,0,1))))
c,s=math.cos(math.radians(120)),math.sin(math.radians(120))
L.append(tween('pivot',inst('flat',620,390,'graphic',g,p=(0,40)),inst('flat',620+s*40,390+40-c*40,'graphic',g,m=(c,s,-s,c),p=(0,40))))
ease='<tweens><CustomEase target="all"><Point/><Point x="0.1" y="1.2"/><Point x="0.6" y="-0.4"/><Point x="1" y="1"/></CustomEase></tweens>'
L.append(tween('ease',inst('flat',230,470,'graphic',g),inst('flat',630,470,'graphic',g),T+' hasCustomEase="true"',ease))
L.append(layer('swap',fr(0,15,inst('flat',30,560,'graphic',g),T)+fr(15,15,inst('clock',200,560,'graphic',g),T)+fr(30,6,inst('flat',400,560,'graphic',g))))
c,s=math.cos(math.radians(45)),math.sin(math.radians(45))
L.append(tween('win',inst('flat',700,300,'graphic',g,m=(1.5,0,0,2)),inst('flat',960,420,'graphic',g,m=(c,s,-s,c)),la='layerType="mask" locked="true"')); m=len(L)-1
L.append(layer('pic',fr(0,36,inst('flat',700,300,'graphic',g,m=(6,0,0,5))),f'parentLayerIndex="{m}" locked="true"'))
L.append(layer('clip',fr(0,36,inst('clock',500,560,'movie clip'))+''))
L.append(layer('btn',fr(0,36,inst('clock',500,620,'button'))))
L.append(layer('nest',fr(0,10,inst('clock',30,640,'graphic',g))+fr(10,26,inst('clock',160,640,'graphic',g+' firstFrame="2"'))))
inc=''.join(f'<Include href="{n}.xml" itemIcon="1" loadImmediate="false" itemID="5b0000{i:02x}-00000001" lastModified="1700000000"/>' for i,n in enumerate(S))
doc=f'<DOMDocument {NS} width="1200" height="800" frameRate="24" currentTimeline="1" xflVersion="2.97" creatorInfo="Adobe Animate" platform="Windows" versionInfo="Saved by Animate Windows 23.0" majorVersion="23" buildNumber="1"><symbols>{inc}</symbols><timelines><DOMTimeline name="Scene 1"><layers>{"".join(L)}</layers></DOMTimeline></timelines></DOMDocument>'
z=zipfile.ZipFile('k4/k4.fla','w'); z.writestr('mimetype','application/vnd.adobe.xfl'); z.writestr('DOMDocument.xml',doc)
for i,(n,b) in enumerate(S.items()): z.writestr(f'LIBRARY/{n}.xml',sym(n,b,i))
z.close()
