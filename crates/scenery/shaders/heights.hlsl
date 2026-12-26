// The first pass: the height map of a landscape, from the grids water has run over
// (terrain.rs) and what is too fine for them.
#include "common.hlsli"

cbuffer Piece : register(b0) {
    // The first texel of the piece, the size of the map, and which of the two it is.
    uint2 corner;
    float map_size;
    uint hollows;
    // Of each grid: its corner on the ground and its size.
    float4 grids[3];
};

Texture2D<float> grid0 : register(t0);
Texture2D<float> grid1 : register(t1);
Texture2D<float> grid2 : register(t2);
Texture2D<float4> around0 : register(t3);
Texture2D<float4> around1 : register(t4);
Texture2D<float4> around2 : register(t5);
RWTexture2D<float> height_map : register(u0);
RWTexture2D<float4> hollow_map : register(u1);

float4 cubic(float t) {
    float4 n = float4(1, 2, 3, 4) - t, q = n * n * n;
    float x = q.x, y = q.y - 4 * q.x, z = q.z - 4 * q.y + 6 * q.x;
    return float4(x, y, z, 6 - x - y - z) / 6;
}

// Height and hollows of a grid, smooth between its points.
float4 grid(Texture2D<float> h, Texture2D<float4> around, float2 p, float4 place) {
    float2 u = (p - place.xy) / place.z, e = min(u, 1 - u);
    float inside = smoothstep(0, .02, min(e.x, e.y));
    if (inside <= 0) return 0;
    float size = place.w;
    float2 v = u * size - .5, f = frac(v);
    v -= f;
    float4 x = cubic(f.x), y = cubic(f.y);
    float4 c = v.xxyy + float2(-.5, 1.5).xyxy;
    float4 s = float4(x.xz + x.yw, y.xz + y.yw);
    float4 o = (c + float4(x.yw, y.yw) / s) / size;
    float sx = s.x / (s.x + s.y), sy = s.z / (s.z + s.w);
    float height = lerp(lerp(h.SampleLevel(smooth_sampler, o.yw, 0),
                             h.SampleLevel(smooth_sampler, o.xw, 0), sx),
                        lerp(h.SampleLevel(smooth_sampler, o.yz, 0),
                             h.SampleLevel(smooth_sampler, o.xz, 0), sx), sy);
    return float4(height, around.SampleLevel(smooth_sampler, u, 0).xyz) * inside;
}

float4 land(float2 p) {
    return grid(grid0, around0, p, grids[0]) + grid(grid1, around1, p, grids[1])
        + grid(grid2, around2, p, grids[2]);
}

float stones(float2 p, float scale, float share) {
    float2 q = p * scale, i = floor(q);
    float b = 0;
    [loop] for (int y = -1; y <= 1; y++) [loop] for (int x = -1; x <= 1; x++) {
        float2 c = i + float2(x, y);
        float k = hash2(c + 17);
        if (k > share) continue;
        float2 d = q - c - (float2(hash2(c + 3), hash2(c + 9)) * .8 + .1);
        float a = hash2(c + 5) * 6.28;
        d = float2(cos(a) * d.x - sin(a) * d.y, sin(a) * d.x + cos(a) * d.y);
        float r = .12 + .30 * pow(hash2(c + 31), 3);
        float dd = max(abs(d.x) * .9 + abs(d.y) * .45, abs(d.y) * 1.05)
            + .16 * r / .2 * (noise2(q * 5 + k * 50) - .5);
        b = max(b, min(max(r - dd, 0) * 1.7,
                       r * (.75 + .5 * noise2(q * 3 + k * 90) + .5 * d.x / r)));
    }
    return b / scale;
}

// Stones of three sizes in patches, where the ground is not covered deep.
float scattered(float2 p, float2 from, float2 to) {
    if (p.y >= to.y) return 0;
    float patches = smoothstep(.42, .7, fbm(p * .55 + 11, 3));
    float s = max(stones(p, 1.6, .30 * patches),
                  max(stones(p + 9, 4, .38 * patches), stones(p + 4, 10, .30 * patches)));
    return s * smoothstep(from.x, from.y, p.y) * smoothstep(to.y, to.x, p.y);
}

// Tufts of dry grass: thin blades that lean out of a middle.
float tufts(float2 p, float scale, float share) {
    float2 q = p * scale, i = floor(q);
    float b = 0;
    [loop] for (int y = -1; y <= 1; y++) [loop] for (int x = -1; x <= 1; x++) {
        float2 c = i + float2(x, y);
        float k = hash2(c + 61);
        if (k > share) continue;
        float2 d = q - c - (float2(hash2(c + 5), hash2(c + 15)) * .8 + .1);
        float r = .12 + .22 * hash2(c + 25), e = length(d) / r;
        if (e > 1.3) continue;
        float blade = .5 + .5 * sin(atan2(d.y, d.x) * (9 + floor(k / share * 6)) + k * 90 + e * 2);
        b = max(b, r * saturate(1.15 - e - .75 * blade * e) * (.55 + .9 * noise2(q * 31)));
    }
    return b / scale;
}

// Bare sandstone in layers: flat steps with broken edges, a hand high.
float slabs(float2 p, float2 at) {
    float2 bent = p + .16 * float2(noise2(p * 5), noise2(p * 5 + 9)) + .035 * float2(noise2(p * 23), noise2(p * 23 + 5));
    float h = fbm(bent * .62 + at, 4) * 9, step_ = floor(h), rest = h - step_;
    // Joints across the layers split them into blocks.
    float joint = min(abs(frac(dot(bent, float2(1.1, .5)) + hash2(step_.xx) * 3) - .5),
                      abs(frac(dot(bent, float2(-.45, .9)) + hash2(step_.xx + 7) * 3) - .5));
    return (step_ + smoothstep(0, .13, rest) + .10 * rest) * .030 - .020 * smoothstep(.035, .0, joint);
}

// Conifers as cones, each in its own cell.
float trees(float2 p, float scale, float share, out float which) {
    float2 q = p * scale, i = floor(q);
    float b = 0;
    which = 0;
    [loop] for (int y = -1; y <= 1; y++) [loop] for (int x = -1; x <= 1; x++) {
        float2 c = i + float2(x, y);
        float k = hash2(c + 41);
        if (k > share) continue;
        float2 d = q - c - (float2(hash2(c + 3), hash2(c + 9)) * .9 + .05);
        float tall = 1.2 + 1.7 * hash2(c + 23) * hash2(c + 57);
        float r = length(d);
        float around = atan2(d.y, d.x);
        // Branches in whorls, each a little wider than the one above.
        float cone = tall * (1.12 - 1.12 * r / (.30 + .12 * tall));
        cone += .22 * sin(around * 5 + k * 30 + cone * 9) * r - .20 * frac(cone * 5.5) * saturate(r * 6);
        if (cone > b) { b = cone; which = k / share; }
    }
    return b / scale;
}

#if SCENE == VOLCANO || SCENE == GLACIER
// Plates that float: how far a point is from the edge of its own. `which` is the plate.
float plates(float2 q, out float which) {
    float2 i = floor(q), own = 0;
    float first = 9, second = 9;
    [loop] for (int y = -1; y <= 1; y++) [loop] for (int x = -1; x <= 1; x++) {
        float2 c = i + float2(x, y);
        float d = length(q - c - float2(hash2(c), hash2(c + 7)));
        if (d < first) { second = first; first = d; own = c; } else second = min(second, d);
    }
    which = hash2(own + 19);
    return second - first;
}
#endif

#if SCENE == BASALT
// Six-sided columns: the middle of the one a point is in, and how far its edge is.
float3 column(float2 p, float size) {
    const float2 STEP = float2(1, 1.7320508);
    float2 q = p / size;
    float2 a = q - STEP * (floor(q / STEP) + .5), b = q - STEP * (floor(q / STEP + .5));
    float2 r = dot(a, a) < dot(b, b) ? a : b, side = abs(r);
    return float3((q - r) * size, .5 - max(side.x, dot(side, float2(.5, .8660254))));
}
#endif

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint2 at = id.xy + corner;
    if (any(at >= (uint)map_size)) return;
    float2 p = map_to_ground((at + .5) / map_size);
    float z = p.y;
    float4 a = land(p);
    float h = a.x, lying = 0;

#if SCENE == MOUNTAINS || SCENE == CANYON || SCENE == VOLCANO
    float near = smoothstep(26, 12, z), level = exp(-max(a.x, 0) * 5);
    float steep = smoothstep(-.06, .10, abs(a.y) + .6 * abs(a.z));
#if SCENE == MOUNTAINS
    float drift = .20 * fbm(p * float2(.40, 1) + 3, 3)
        + .07 * noise2(p * float2(1, 2.9) + fbm(p * .6, 2) * 2)
        + .05 * pow(1 - abs(2 * noise2(p * float2(.7, 2.3) + float2(1.6 * fbm(p * .5, 3), 4)) - 1), 3);
#else
    float drift = .16 * fbm(p * .5 + 3, 4) - .05 * ridges(p * .45 + 8, 4) + .006 * fbm(p * 9, 4);
#endif
    h += drift * level;
    h += smoothstep(.12, .7, a.x) * near * (.030 * (ridges(p * 4.7, 6) - .45) * (.4 + .6 * steep)
        + .010 * (ridges(p * 19 + 5, 4) - .45));
    lying = scattered(p, float2(2.9, 3.5), float2(8, 12)) * smoothstep(.45, .1, a.x);
#if SCENE == MOUNTAINS
    lying *= smoothstep(.012, .05, a.x);
#endif
    h += max(lying - .012, 0);
    lying = saturate(lying * 30);
#if SCENE == VOLCANO
    // Old lava on the plain: clinker heaped up in tongues, broken into blocks.
    float plain = smoothstep(.9, .1, a.x), close = smoothstep(30, 10, z);
    float2 bent = p + .22 * float2(fbm(p * 1.3, 3), fbm(p * 1.3 + 9, 3));
    float tongues = smoothstep(.34, .56, fbm(bent * float2(.55, .38) + 5, 4));
    float blocks = ridges(bent * 2.6 + 3, 6);
    h += plain * tongues * (.10 + .30 * (blocks - .30));
    h += plain * close * tongues * .05 * (ridges(bent * 11 + 7, 5) - .4);
    h += plain * close * .7 * max(stones(p + 3, 8, .30 * tongues + .08), stones(p + 5, 19, .45 * tongues + .12));
    // The stream has dug a bed on the slope and built banks on the plain.
    float3 s = stream(p);
    float bank = exp(-pow((s.x - 1.15) * 2.6, 2)), bed = smoothstep(1.05, .75, s.x);
    float flat_ = a.x + drift * level;
    h = lerp(h, flat_ + (s.y < .45 ? -.05 : .05 * plain), bed) + bank * s.z * .20 * (.6 + .8 * noise2(p * 7));
    // Its crust floats in plates.
    if (bed > 0) {
        float which;
        float2 q = p * float2(8.5, 6) + 1.2 * float2(noise2(p * 5), noise2(p * 5 + 9))
            + .4 * float2(noise2(p * 23), noise2(p * 23 + 5));
        float crust = smoothstep(.0, .11, plates(q, which));
        // Many of the gaps have cooled and closed.
        crust = max(crust, smoothstep(.42, .58, fbm(p * 2.2 + 13, 4) + .2 * (which - .5)));
        h += bed * crust * s.z * .055;
        lying = bed * (1 - crust);
    } else lying = 0;
#endif
#if SCENE == CANYON
    float plain = smoothstep(.14, .03, a.x), close = smoothstep(20, 8, z);
    // Rock lies bare in some places and beneath sand and gravel in others.
    float bare = smoothstep(.47, .56, fbm(p * float2(.30, .42) + 21, 4));
    h += plain * bare * (slabs(p, 4) - .10) * smoothstep(34, 16, z);
    // What little rain there is has cut small channels.
    float channel = 1 - abs(2 * fbm(p * float2(.34, .26) + 40, 5) - 1);
    h -= plain * (1 - bare) * .085 * smoothstep(.90, .985, channel);
    float patches = smoothstep(.45, .62, fbm(p * .8 + 14, 4));
    float gravel = max(stones(p + 3, 9, .10 + .25 * patches),
                       max(stones(p + 5, 21, .25 + .35 * patches), stones(p + 8, 46, .55) * smoothstep(9, 5, z)));
    h += gravel * plain * close * .85;
    float grass = max(tufts(p, 10, .02 + .30 * patches), tufts(p + 5, 17, .04 + .50 * patches))
        * plain * (1 - .8 * bare) * smoothstep(26, 14, z);
    h += grass;
    lying = saturate(grass * 90);
#endif

#elif SCENE == COAST || SCENE == FJORD
    float under = -.10 + .05 * fbm(p * .7, 3);
    h = a.x > 0 ? a.x + .02 * (ridges(p * 6, 5) - .4) * smoothstep(0, .3, a.x) : 0;
    h = lerp(under, h, smoothstep(0, .06, a.x));
#if SCENE == FJORD
    // Woods as far up as there is soil, in the hollows and not on the walls.
    float2 e = float2(.12, 0);
    float2 slope = float2(land(p + e.xy).x - a.x, land(p + e.yx).x - a.x) / e.x;
    float which, wood = smoothstep(1.9, .9, length(slope)) * smoothstep(.07, .16, a.x)
        * smoothstep(2.1, 1.0, a.x + 1.2 * (fbm(p * 1.1, 4) - .5)) * smoothstep(.34, .52, fbm(p * .8 + 5, 4) + .1);
    float tree = z < 34 ? trees(p, 13, wood, which) : 0;
    h += tree;
    lying = tree > 0 ? .25 + .75 * which : 0;
#endif

#elif SCENE == PILLARS
    float2 e = float2(.07, 0);
    float2 slope = float2(land(p + e.xy).x - a.x, land(p + e.yx).x - a.x) / e.x;
    float which, wood = smoothstep(2.4, 1.2, length(slope)) * smoothstep(.22, .46, fbm(p * 1.7 + 7, 4));
    float floor_ = .55 * fbm(p * .33 + 2, 4) * exp(-a.x * 2);
    float tree = max(trees(p, 9, wood * .9, which) * 1.05, .10 * wood * fbm(p * 15, 3));
    h += floor_ + tree + .05 * (ridges(p * 3.1, 5) - .4) * smoothstep(.2, 1, a.x);
    lying = tree > .02 ? .25 + .75 * which : 0;

#elif SCENE == GLACIER
    float rock = grid(grid1, around1, p, grids[1]).x, ice = grid(grid0, around0, p, grids[0]).x + grid(grid2, around2, p, grids[2]).x;
    float under = -.10 + .05 * fbm(p * .7, 3), which, drifting;
    h = lerp(under, a.x, smoothstep(0, .05, a.x));
    // Crevasses across the stream of the ice.
    float torn = smoothstep(.75, 1.2, ice) * smoothstep(13, 15, z) * smoothstep(30, 19, z)
        * smoothstep(.36, .56, fbm(p * .33 + 4, 3) + .16 * smoothstep(20, 16, z));
    float2 bent = p + .5 * float2(fbm(p * .7, 3), fbm(p * .7 + 9, 3));
    float gaps = plates(bent * float2(.8, 2.3), which);
    h -= torn * (.30 * smoothstep(.16, .0, gaps) + .13 * which);
    h += .03 * (ridges(p * 5 + 3, 5) - .4) * smoothstep(.05, .3, ice);
    // Small floes, many where the wind has pushed them together.
    float2 q = p * float2(1.5, 1.9) + .5 * float2(noise2(p * 2.3), noise2(p * 2.3 + 7));
    float edge = plates(q, which), share = smoothstep(.40, .66, fbm(p * float2(.35, .6) + 6, 4)) * .85;
    float floe = which < share ? smoothstep(.16, .22, edge + .10 * (noise2(p * 9) - .5)) : 0;
    edge = plates(q * 3.1 + 5, drifting);
    float crumb = drifting < share * .8 + .015 ? smoothstep(.20, .28, edge) : 0;
    float afloat = max(floe * (.035 + .05 * frac(which * 37)), crumb * .022) * (1 + .5 * (fbm(p * 6, 4) - .5));
    afloat *= smoothstep(21, 15, z);
    if (a.x < .02) h = afloat > .004 ? afloat : under;
    // Where rock stands out of the ice.
    lying = smoothstep(.10, .45, rock - .25 * fbm(p * 1.1, 4));

#elif SCENE == BASALT
    float under = -.10 + .05 * fbm(p * .7, 3), size = z < 9.5 ? .115 : .21;
    float3 at_ = column(p, size);
    float own = hash2(round(at_.xy / size * 2) + 11), top = land(at_.xy).x;
    // Each column has broken off at a height of its own, and whole steps of them together.
    float step_ = .42 * (z < 9.5 ? 1 : 2), level = top / step_ + .8 * (fbm(at_.xy * 1.3 + 3, 3) - .5);
    float tall = top > .03 ? max(lerp(top, (floor(level) + smoothstep(.45, 1, frac(level))) * step_, .75)
        + (own - .5) * size * 1.3 + (own > .93 ? size : 0), size * .4) : 0;
    float joint = smoothstep(.0, .10, at_.z);
    // Higher up and far away it is broken rock.
    float whole = smoothstep(0, .35, a.x - (z < 9.5 ? 1.5 : 1.0) - 1.0 * (fbm(p * .8 + 9, 3) - .5));
    whole = max(whole, smoothstep(24, 27, z));
    tall = lerp(tall, a.x, a.x > 0 ? whole : 0);
    joint = max(joint, whole);
    float stone = tall > 0 ? tall - size * .45 * (1 - joint) + .008 * fbm(p * 22, 3) : -1;
    // The beach runs out in tongues.
    float shore = 6.1 + .8 * sin(p.x * .55 + 1) + 1.3 * (fbm(p * .7, 4) - .5) - .10 * p.x;
    float sand = clamp((shore - z) * .052, under, .30) + .010 * (fbm(p * 2.2, 5) - .5);
    float gravel_ = max(stones(p, 2.2, .06), max(stones(p + 3, 6, .14), stones(p + 7, 15, .25)))
        * smoothstep(9, 6, z) * smoothstep(-.04, .02, sand);
    h = max(sand + gravel_ * .8, stone);
    // Which column it is, for its colour.
    lying = stone > sand ? .25 + .75 * lerp(own, 0, whole) : 0;

#elif SCENE == FOREST
    float which;
    float wood = smoothstep(.36, .52, fbm(p * .42 + 7, 4) + .16 * smoothstep(3, 9, z) + .12 * saturate(a.x));
    // Bare rock on the highest ridges.
    wood *= smoothstep(4.6, 3.9, a.x + .5 * fbm(p * 1.3, 3));
    float tree = trees(p, 9.5, wood, which);
    h += .10 * fbm(p * .8, 4) + tree;
    lying = tree > 0 ? .25 + .75 * which : 0;
#endif

    if (hollows) hollow_map[at] = float4(clamp(a.yzw, -1, 1), lying);
    else height_map[at] = h;
}
