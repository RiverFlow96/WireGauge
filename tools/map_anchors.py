"""Reproducible point-on-surface anchors for the compact Natural Earth SVG paths.

They identify countries schematically, not measured VPN servers or IP positions.
"""
import re

def rings(path):
    return [[tuple(map(float,p)) for p in re.findall(r"(-?\d+(?:\.\d+)?),(-?\d+(?:\.\d+)?)",ring)] for ring in path.split("M") if ring.strip()]

def area(ring):
    return abs(sum(a[0]*b[1]-b[0]*a[1] for a,b in zip(ring,ring[1:]+ring[:1])))/2

def intersections(ring,y):
    return [a[0]+(y-a[1])*(b[0]-a[0])/(b[1]-a[1]) for a,b in zip(ring,ring[1:]+ring[:1]) if (a[1]>y)!=(b[1]>y)]

def inside(path,point):
    x,y=point
    return sum(v>x for ring in rings(path) for v in intersections(ring,y))%2==1

def anchor_for_path(path):
    polys=rings(path)
    largest=max(polys,key=area)
    lo,hi=min(p[1] for p in largest),max(p[1] for p in largest)
    # Try scanlines near the centre, with a weak penalty for peripheral points.
    candidates=[]
    for i in range(1,40):
        y=lo+(hi-lo)*i/40
        xs=sorted(intersections(largest,y))
        for a,b in zip(xs[::2],xs[1::2]):
            x=(a+b)/2
            point=[round(x,3),round(y,3)]
            if inside(path,point):
                candidates.append(((b-a)*(1-.65*abs(i/40-.5)),point))
    if not candidates:
        raise ValueError("country path has no interior sample")
    return max(candidates,key=lambda c:c[0])[1]
