import math
src=open('mkh3.py').read(); src=src.replace('h3/h3.fla','h4/h4.fla').replace('height="940"','height="620"')
i=src.index("\nS={'A'"); j=src.index("\ninc=''.join"); head,tail=src[:i],src[j:]
exec(head)
def at(n,x,y,sx,sy,inner='',rot=0):
    c,q=math.cos(math.radians(rot)),math.sin(math.radians(rot))
    return f'<DOMSymbolInstance libraryItemName="{n}" symbolType="graphic" loop="loop"><matrix><Matrix a="{sx*c}" b="{sx*q}" c="{-sy*q}" d="{sy*c}" tx="{x}" ty="{y}"/></matrix><transformationPoint><Point x="0" y="0"/></transformationPoint>{inner}</DOMSymbolInstance>'
mc=lambda s:s.replace('graphic" loop="loop','movie clip')
def F(x,y): return f'<filters><BlurFilter blurX="{x}" blurY="{y}" quality="2"/></filters>'
B=F(16,16); G='<filters><GlowFilter blurX="16" blurY="16" color="#0033CC" quality="2"/></filters>'
R=lambda w:rect('#C05030',0,0,w,w)
S={'A':R(100),'B':R(30),'C':mc(at('B',0,0,3.3333,3.3333,B)),'E':at('B',0,0,3.3333,3.3333),'F':mc(at('B',0,0,3.3333,3.3333,G))}
S['D']=mc(at('A',0,0,1,1,B))
els=mc(at('A',60,60,1,1,B))+mc(at('B',260,60,3.3333,3.3333,B))+at('C',460,60,1,1)+at('D',660,60,.5,.5)+mc(at('E',860,60,1,1,B))
els+=mc(at('E',60,260,.5,.5,B))+mc(at('A',260,260,1,.3,B))+mc(at('A',480,260,1,.3,B,30))+at('F',660,260,.5,.5)+mc(at('E',860,260,1,1,G))
els+=mc(at('A',260,460,.2,1,F(40,4)))+mc(at('A',500,460,1,.3,F(40,0),30))
exec(tail)
