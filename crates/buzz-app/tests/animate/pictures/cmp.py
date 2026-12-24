from PIL import Image,ImageChops
import math,sys,os
fs=[f for f in (211,929,1732,2451,3211,3930) if os.path.exists(f'here_{f}.png')]; W=Image.new('RGB',(3*480,len(fs)*270))
for i,f in enumerate(fs):
    a=Image.open(f'anim_{f}.png').convert('RGBA'); a=Image.alpha_composite(Image.new('RGBA',a.size,'white'),a).convert('RGB'); b=Image.open(f'here_{f}.png').convert('RGB')
    if a.size!=b.size: print(f,a.size,b.size); a=a.resize(b.size)
    d=ImageChops.difference(a,b); h=d.convert('L').histogram(); n=sum(h); mse=sum(v*k*k for k,v in enumerate(h))/n
    print(f,'PSNR %.1f dB'%(10*math.log10(65025/max(mse,1e-9))),'clearly different %.2f%%'%(sum(h[40:])/n*100))
    for j,im in enumerate((a,b,d.point(lambda v:min(255,v*3)))): W.paste(im.resize((480,270)),(j*480,i*270))
W.save('compare.png')
