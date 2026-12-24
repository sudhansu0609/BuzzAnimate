import zipfile,io
from PIL import Image,ImageDraw
src=open('mkfx.py').read(); exec(src[:src.index('modes=')])
def shape(fill,x=0,y=0,w=60,h=60):
    return rect('#000000',x,y,w,h).replace('<SolidColor color="#000000"/>',fill)
def item(n,body): return f'<DOMSymbolItem {NS} name="{n}" itemID="5a00000{ord(n[0])-60:x}-00000001" symbolType="graphic" lastModified="1700000000"><timeline><DOMTimeline name="{n}"><layers><DOMLayer name="a" color="#4FFF4F"><frames><DOMFrame index="0" keyMode="9728"><elements>{body}</elements></DOMFrame></frames></DOMLayer></layers></DOMTimeline></timeline></DOMSymbolItem>'
def use(n,x,y,inner='',color=''): return f'<DOMSymbolInstance libraryItemName="{n}" symbolType="movie clip"><matrix><Matrix tx="{x}" ty="{y}"/></matrix><transformationPoint><Point x="30" y="30"/></transformationPoint>{color}{inner}</DOMSymbolInstance>'
A40='<color><Color alphaMultiplier="0.4"/></color>'
S={'A':shape('<SolidColor color="#C05030" alpha="0.4"/>'),
'B':shape('<RadialGradient><matrix><Matrix a="0.0366" d="0.0366" tx="30" ty="30"/></matrix><GradientEntry color="#C05030" ratio="0"/><GradientEntry color="#C05030" alpha="0" ratio="1"/></RadialGradient>'),
'C':shape('<LinearGradient><matrix><Matrix a="0.0366" d="0.0366" tx="30" ty="30"/></matrix><GradientEntry color="#C05030" ratio="0"/><GradientEntry color="#C05030" alpha="0" ratio="1"/></LinearGradient>'),
'D':shape('<SolidColor color="#C05030"/>'),
'E':use('D',0,0,'',A40).replace(' symbolType="movie clip"',' symbolType="graphic" loop="loop"'),
'F':'<DOMBitmapInstance libraryItemName="cut.png"><matrix><Matrix tx="0" ty="0"/></matrix></DOMBitmapInstance>',
'G':shape('<SolidColor color="#C05030"/>',0,0,60,30)+''.join([]) }
fx=['','<GlowFilter blurX="20" blurY="20" color="#0033CC" quality="2"/>','<GlowFilter blurX="20" blurY="20" color="#0033CC" strength="2" quality="2"/>','<DropShadowFilter blurX="8" blurY="8" distance="12" quality="2"/>','<GlowFilter blurX="20" blurY="20" color="#0033CC" knockout="true" quality="2"/>','<GlowFilter blurX="12" blurY="12" color="#0033CC" inner="true" quality="2"/>','<BevelFilter blurX="8" blurY="8" quality="2"/>']
els=''
for r,n in enumerate('ABCDEF'):
    for c,f in enumerate(fx): els+=use(n,40+c*120,40+r*120,f'<filters>{f}</filters>' if f else '',A40 if n=='D' else '')
S['H']=use('D',0,0,f'<filters>{fx[1]}</filters>')
S['I']=use('D',0,0,f'<filters>{fx[3]}</filters>')
cs=['<color><Color alphaMultiplier="0.4"/></color>','<color><Color brightness="-0.5"/></color>','<color><Color tintMultiplier="0.5" tintColor="#FFFF00"/></color>']
for r,n in enumerate('HI'):
    for c,k in enumerate(cs): els+=use(n,40+(r*3+c)*120,760,'',k)
els+=use('D',760,760,f'<filters>{fx[1]}</filters>',cs[2])
inc=''.join(f'<Include href="{n}.xml" itemIcon="1" loadImmediate="false" itemID="5a00000{ord(n)-60:x}-00000001" lastModified="1700000000"/>' for n in S)
doc=f'<DOMDocument {NS} width="880" height="860" frameRate="24" currentTimeline="1" xflVersion="2.97" creatorInfo="Adobe Animate" platform="Windows" versionInfo="Saved by Animate Windows 23.0" majorVersion="23" buildNumber="1"><media><DOMBitmapItem name="cut.png" itemID="5a0000aa-00000001" sourceExternalFilepath="./LIBRARY/cut.png" sourceLastImported="1700000000" allowSmoothing="true" compressionType="lossless" useImportedJPEGData="false" quality="80" href="cut.png" frameRight="1200" frameBottom="1200"/></media><symbols>{inc}</symbols><timelines><DOMTimeline name="Scene 1"><layers><DOMLayer name="fx" color="#4FFF4F"><frames><DOMFrame index="0" keyMode="9728"><elements>{els}</elements></DOMFrame></frames></DOMLayer></layers></DOMTimeline></timelines></DOMDocument>'
im=Image.new('RGBA',(240,240),(0,0,0,0)); ImageDraw.Draw(im).polygon([(120,10),(230,220),(10,220)],fill=(40,140,60,255)); im=im.resize((60,60),Image.LANCZOS); b=io.BytesIO(); im.save(b,'PNG')
z=zipfile.ZipFile('h2/h2.fla','w'); z.writestr('mimetype','application/vnd.adobe.xfl'); z.writestr('DOMDocument.xml',doc)
for n,b_ in S.items(): z.writestr(f'LIBRARY/{n}.xml',item(n,b_))
z.writestr('LIBRARY/cut.png',b.getvalue()); z.close()
