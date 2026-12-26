// Broken rock in three dimensions. A height map smears on steep faces; this does not. It is
// ledges along tilted strata and cracks across them, down to the size of a pixel.

Texture2D<float> heights : register(t0);

float height(float2 p) { return heights.SampleLevel(smooth_sampler, ground_to_map(p), 0); }

#if SCENE == CANYON
static const float ROCK_DEPTH = .06;
static const float3 LEDGES = float3(.45, 3.1, .45);
static const float3 CRACKS = float3(2.1, .32, 2.1);
static const float2 TILT = float2(.02, -.01);
#elif SCENE == COAST
static const float ROCK_DEPTH = .15;
static const float3 LEDGES = float3(.9, 1.7, .9);
static const float3 CRACKS = float3(1.9, .6, 1.9);
static const float2 TILT = float2(.34, -.20);
#elif SCENE == PILLARS
static const float ROCK_DEPTH = .07;
static const float3 LEDGES = float3(.6, 2.4, .6);
static const float3 CRACKS = float3(2.4, .38, 2.4);
static const float2 TILT = float2(.05, -.03);
#elif SCENE == BASALT
static const float ROCK_DEPTH = .022;
static const float3 LEDGES = float3(.9, 1.7, .9);
static const float3 CRACKS = float3(1.9, .9, 1.9);
static const float2 TILT = float2(0, 0);
#else
static const float ROCK_DEPTH = .12;
static const float3 LEDGES = float3(.8, 1.5, .8);
static const float3 CRACKS = float3(1.5, .75, 1.5);
static const float2 TILT = float2(.30, -.16);
#endif

// `px` is the size of a pixel there: nothing smaller is computed.
float broken(float3 p, float px) {
    float3 w = float3(noise3(p * 1.3), noise3(p * 1.3 + 19), noise3(p * 1.3 + 43));
#if SCENE == CANYON || SCENE == PILLARS
    float3 q = p + .12 * w;
#else
    float3 q = p + .34 * w;
#endif
    q.y += TILT.x * q.x + TILT.y * q.z;
    float a = .5, s = 0, f = 2.3, k = 1;
    [loop] for (int i = 0; i < 8; i++) {
        if (f * px > 1.1) break;
        float n;
        if ((i & 1) == 0) {
            n = facet(q * f * LEDGES + w.yzx * 1.5);
        } else {
            n = min(abs(2 * noise3(q * f * CRACKS + i * 7.3) - 1) * 2.4, 1);
            n = .25 + .75 * n;
        }
        s += a * (n - .55) * k;
        k = .35 + .8 * noise3(q * f * .6 + i * 3.1);
#if SCENE != CANYON && SCENE != PILLARS
        q = float3(.83, .22, .51) * q.x + float3(-.31, .95, .09) * q.y + float3(-.46, -.23, .86) * q.z;
#endif
        f *= 1.93;
        a *= .645;
    }
    return s;
}

// How far `p` is from the surface, about.
float surface(float3 p, float px) {
#if SCENE == PILLARS
    // Wide enough not to take a tree for a wall.
    float e = .11 + .0015 * p.z;
#else
    float e = .03 + .0015 * p.z;
#endif
    float h = p.y - height(p.xz);
#if SCENE == FOREST
    // Boughs and grass: the closer, the finer. Trees stand steeply, a meadow does not.
    if (h > .12 || px > .02) return h * .55;
    float2 slope = float2(height(p.xz + float2(e, 0)) - height(p.xz - float2(e, 0)),
                          height(p.xz + float2(0, e)) - height(p.xz - float2(0, e))) / (2 * e);
    float boughs = smoothstep(.7, 1.8, length(slope));
    float leaves = .7 * (noise3(p * float3(24, 44, 24)) - .5);
    if (px < .010) leaves += noise3(p * float3(58, 90, 58)) - .5;
    if (px < .004) leaves += .6 * (noise3(p * float3(130, 170, 130)) - .5);
    return (h - lerp(.012, .060, boughs) * leaves * smoothstep(.02, .008, px)) * .5;
#else
    float4 near = float4(height(p.xz + float2(e, 0)), height(p.xz - float2(e, 0)),
                         height(p.xz + float2(0, e)), height(p.xz - float2(0, e)));
    float2 g = float2(near.x - near.y, near.z - near.w) / (2 * e);
    float ny = 1 / sqrt(1 + dot(g, g));
    // Over the edge of a wall the slope alone would put the rock above its top.
    float over = p.y - max(max(near.x, near.y), max(near.z, near.w)), d = max(h * ny, over);
#if SCENE == PILLARS
    float m = smoothstep(.60, .34, ny);
#elif SEA
    float m = smoothstep(.985, .82, ny) * smoothstep(-.06, .12, p.y);
#else
    float m = smoothstep(.90, .66, ny) * (.15 + .85 * smoothstep(.05, .6, p.y));
#endif
    m *= smoothstep(.03, 0, over);
    if (m <= 0 || d > ROCK_DEPTH * .8) return d - ROCK_DEPTH * .35 * m;
    return d - ROCK_DEPTH * m * broken(p, px);
#endif
}
