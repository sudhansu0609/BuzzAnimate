import io,zipfile
src=open('mkh.py').read(); exec(src[:src.index("S={'A'")])
from PIL import Image,ImageDraw
def png(im): b=io.BytesIO(); im.save(b,'PNG'); return b.getvalue()
ph=Image.new('RGBA',(100,100),(60,120,190,255)); d=ImageDraw.Draw(ph); d.rectangle((0,60,100,100),fill=(60,130,50,255)); d.ellipse((60,10,85,35),fill=(250,220,60,255)); d.rectangle((15,35,45,75),fill=(170,60,40,255))
cut=Image.new('RGBA',(100,100),(0,0,0,0)); d=ImageDraw.Draw(cut); d.ellipse((20,20,80,80),fill=(200,60,60,255)); d.rectangle((40,40,60,60),fill=(250,250,90,255))
crop=lambda n:shape(f'<BitmapFill bitmapPath="{n}"><matrix><Matrix a="20" d="20"/></matrix></BitmapFill>',10,10,60,70)
S={'A':shape('<RadialGradient><matrix><Matrix a="0.061" d="0.061" tx="50" ty="50"/></matrix><GradientEntry color="#FFEE44" ratio="0"/><GradientEntry color="#AA2211" ratio="1"/></RadialGradient>',0,0,100,100),
'B':shape('<LinearGradient><matrix><Matrix a="0.061" d="0.061" tx="50" ty="50"/></matrix><GradientEntry color="#2255CC" ratio="0"/><GradientEntry color="#FFFFFF" ratio="1"/></LinearGradient>',0,0,100,100),
'C':'<DOMBitmapInstance libraryItemName="ph.png"/>','D':'<DOMBitmapInstance libraryItemName="cut.png"/>','E':crop('ph.png')}
fx=['','<BlurFilter blurX="6" blurY="6" quality="1"/>','<BlurFilter blurX="16" blurY="16" quality="2"/>','<BlurFilter blurX="30" blurY="6" quality="2"/>','<BlurFilter blurX="40" blurY="40" quality="3"/>']
els=''.join(use(n,60+c*200,60+r*180,f'<filters>{f}</filters>' if f else '') for r,n in enumerate(S) for c,f in enumerate(fx))
inc=''.join(f'<Include href="{n}.xml" itemIcon="1" loadImmediate="false" itemID="5a00000{ord(n)-60:x}-00000001" lastModified="1700000000"/>' for n in S)
bm=''.join(f'<DOMBitmapItem name="{n}" itemID="5a0000a{i}-00000001" sourceExternalFilepath="./LIBRARY/{n}" sourceLastImported="1700000000" allowSmoothing="true" compressionType="lossless" useImportedJPEGData="false" quality="80" href="{n}" frameRight="2000" frameBottom="2000"/>' for i,n in enumerate(('ph.png','cut.png')))
doc=f'<DOMDocument {NS} width="1060" height="940" frameRate="24" currentTimeline="1" xflVersion="2.97" creatorInfo="Adobe Animate" platform="Windows" versionInfo="Saved by Animate Windows 23.0" majorVersion="23" buildNumber="1"><media>{bm}</media><symbols>{inc}</symbols><timelines><DOMTimeline name="Scene 1"><layers><DOMLayer name="fx" color="#4FFF4F"><frames><DOMFrame index="0" keyMode="9728"><elements>{els}</elements></DOMFrame></frames></DOMLayer></layers></DOMTimeline></timelines></DOMDocument>'
z=zipfile.ZipFile('h3/h3.fla','w'); z.writestr('mimetype','application/vnd.adobe.xfl'); z.writestr('DOMDocument.xml',doc)
for n,b_ in S.items(): z.writestr(f'LIBRARY/{n}.xml',item(n,b_))
z.writestr('LIBRARY/ph.png',png(ph)); z.writestr('LIBRARY/cut.png',png(cut)); z.close()
