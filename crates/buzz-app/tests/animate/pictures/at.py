import re,sys
sys.path.insert(0,'.'); from lib import load
import xml.etree.ElementTree as ET
d=load(sys.argv[1]); fr=int(sys.argv[2]); x=d['DOMDocument.xml']; x=x if isinstance(x,str) else x.decode('utf8')
r=ET.fromstring(re.sub(r'xmlns="[^"]*"','',x))
for t in r.iter('DOMTimeline'):
    for i,l in enumerate(t.iter('DOMLayer')):
        for f in l.iter('DOMFrame'):
            a=int(f.get('index')); b=a+int(f.get('duration','1'))
            if a<=fr<b:
                els=list(f.find('elements') if f.find('elements') is not None else [])
                if els: print(i,l.get('name'),l.get('layerType',''),l.get('parentLayerIndex',''),a,b-1,{k:v for k,v in f.attrib.items() if k not in('index','duration','keyMode')},[(e.tag[3:],(e.get('libraryItemName') or '')[-30:]) for e in els][:5],'FF' if f.find('frameFilters') is not None else '', 'FC' if f.find('frameColor') is not None else '')
