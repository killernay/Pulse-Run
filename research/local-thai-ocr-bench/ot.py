import sys, time
sys.path.insert(0, "OpenThai")
from runtime.line_engine import LineOCR
ocr = LineOCR("OpenThai", threads=2)
for f in ["scan.png", "photo.jpg"]:
    t=time.time(); r = ocr.read(f); dt=time.time()-t
    # rebuild rows using the 'row' ids
    rows={}
    for l in r["lines"]: rows.setdefault(l["row"],[]).append(l)
    out="\n".join("\t".join(x["text"] for x in sorted(v,key=lambda x:x["box"][0][0] if isinstance(x["box"][0],(list,tuple)) else x["box"][0])) for k,v in sorted(rows.items()))
    open(f+".ot.txt","w").write(out+"\n")
    print("====",f,round(dt,2),"s"); print(out)
