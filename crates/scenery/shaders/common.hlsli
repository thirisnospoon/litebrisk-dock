// What the three passes share: noise, and how the height map lies on the ground.
//
// SCENE is one of these, given to the compiler:
#define MOUNTAINS 0
#define VOLCANO 1
#define COAST 2
#define CANYON 3
#define FOREST 4
#define PILLARS 5
#define FJORD 6
#define GLACIER 7
#define BASALT 8

#define SEA (SCENE == COAST || SCENE == FJORD || SCENE == GLACIER || SCENE == BASALT)

SamplerState smooth_sampler : register(s0);

float hash3(float3 p) {
    p = frac(p * .1031);
    p += dot(p, p.zyx + 31.32);
    return frac((p.x + p.y) * p.z);
}

float hash2(float2 p) {
    float3 q = frac(float3(p.xyx) * .1031);
    q += dot(q, q.yzx + 33.33);
    return frac((q.x + q.y) * q.z);
}

float noise2(float2 p) {
    float2 i = floor(p), f = frac(p);
    f = f * f * f * (f * (f * 6 - 15) + 10);
    return lerp(lerp(hash2(i), hash2(i + float2(1, 0)), f.x),
                lerp(hash2(i + float2(0, 1)), hash2(i + float2(1, 1)), f.x), f.y);
}

float noise3(float3 p) {
    float3 i = floor(p), f = frac(p);
    f = f * f * f * (f * (f * 6 - 15) + 10);
    return lerp(lerp(lerp(hash3(i), hash3(i + float3(1, 0, 0)), f.x),
                     lerp(hash3(i + float3(0, 1, 0)), hash3(i + float3(1, 1, 0)), f.x), f.y),
                lerp(lerp(hash3(i + float3(0, 0, 1)), hash3(i + float3(1, 0, 1)), f.x),
                     lerp(hash3(i + float3(0, 1, 1)), hash3(i + float3(1, 1, 1)), f.x), f.y), f.z);
}

// Between octaves the noise is turned, so that its grid does not show.
float2 turned(float2 p) {
    return float2(.8 * p.x - .6 * p.y, .6 * p.x + .8 * p.y);
}

float fbm(float2 p, int octaves) {
    float a = .5, s = 0;
    [loop] for (int i = 0; i < octaves; i++) {
        s += a * noise2(p);
        p = turned(p) * 2.03;
        a *= .5;
    }
    return s;
}

float ridges(float2 p, int octaves) {
    float a = .5, s = 0, w = 1;
    [loop] for (int i = 0; i < octaves; i++) {
        float n = 1 - abs(2 * noise2(p) - 1);
        n *= n;
        s += a * n * w;
        w = saturate(n * 1.6);
        p = turned(p) * 2.07;
        a *= .5;
    }
    return s;
}

// Noise of the size of a pixel, whatever the distance: three directions from -1 to 1. What has
// none of it looks smooth, as nothing outdoors does.
float3 speckle(float3 p, float px) {
    float level = log2(.42 / px), whole = floor(level), part = level - whole;
    float3 s = 0;
    [loop] for (int i = 0; i < 5; i++) {
        float f = exp2(whole - i + 1);
        // The finest one comes in as the coarsest goes.
        float a = (i == 0 ? part : i == 4 ? 1 - part : 1) * (1 + .12 * i);
        float3 q = p * f + i * 17.3;
        s += a * (float3(noise3(q), noise3(q.yzx + 31), noise3(q.zxy + 57)) - .5);
    }
    return s * .55;
}

#if SCENE == VOLCANO
// The middle of the crater and how high its rim stands.
static const float3 CRATER = float3(1.5, 6.1, 17);

// The stream of lava that comes over the rim and down to the eye, in two arms at the foot.
// x: how far from its middle, 1 at its banks. y: how far down it is, 0 at the rim. z: its width.
float3 stream(float2 p) {
    float down = saturate((CRATER.z - .5 - p.y) / 14);
    float bend = .12 * sin(p.y * 2.3 + 1) + .035 * sin(p.y * 6.1) + .5 * (noise2(float2(p.y * .8, 3)) - .5) * smoothstep(0, .3, down);
    float middle_ = lerp(CRATER.x - .1, -.7, smoothstep(.1, 1, down)) + bend + .55 * sin(down * 7) * down;
    float wide = lerp(.075, .42, smoothstep(.15, .95, down)) * (.75 + .5 * noise2(float2(p.y * 1.7, 9)));
    float off = abs(p.x - middle_) / wide;
    // The second arm leaves on the slope.
    float part = saturate((down - .38) / .62);
    float other = middle_ + 3.6 * pow(part, .8) + .25 * sin(p.y * 1.9 + 2) * part, thin = wide * .62;
    if (part > 0 && abs(p.x - other) / thin < off) { off = abs(p.x - other) / thin; wide = thin; }
    if (p.y > CRATER.z - .3) off = 9;
    return float3(off, down, wide);
}
#endif

float triangle_wave(float x) { return abs(frac(x) - .5) * 2; }

float facet(float3 p) {
    return triangle_wave(p.x * .5 + .42 * triangle_wave(p.y * .5
        + .37 * triangle_wave(p.z * .5 + .21 * p.x) + .13 * p.z));
}

// The height map covers what the camera sees: across by direction, along by the logarithm of
// the distance, so that a texel is about as large as a pixel everywhere.
static const float NEAREST = .8;
static const float SPREAD = 3.4;
static const float DEPTH = 4.55;

float2 ground_to_map(float2 p) {
    float z = max(p.y, NEAREST);
    return float2(p.x / z / SPREAD + .5, log(z / NEAREST) / DEPTH);
}

float2 map_to_ground(float2 u) {
    float z = NEAREST * exp(u.y * DEPTH);
    return float2((u.x - .5) * SPREAD * z, z);
}

// How high the eye is.
#if SCENE == COAST
static const float EYE = 1.35;
#elif SCENE == FOREST
static const float EYE = 2.5;
#elif SCENE == PILLARS
static const float EYE = 3.3;
#elif SCENE == FJORD
static const float EYE = 1.9;
#else
static const float EYE = 1.62;
#endif

// The direction of a point of the picture, in pixels from the bottom left.
float3 ray(float2 at, float2 size) {
    float2 uv = (2 * at - size) / size.y;
    uv.x *= min(1, 1.78 / (size.x / size.y));
    return normalize(float3(uv.x, uv.y + .07, 1.7));
}

// A direction in two numbers from -1 to 1.
float2 fold(float3 n) {
    n /= abs(n.x) + abs(n.y) + abs(n.z);
    float2 back = (1 - abs(n.zx)) * (n.xz >= 0 ? 1 : -1);
    return n.y >= 0 ? n.xz : back;
}

float3 unfold(float2 e) {
    float3 n = float3(e.x, 1 - abs(e.x) - abs(e.y), e.y);
    float t = saturate(-n.y);
    n.xz += n.xz >= 0 ? -t : t;
    return normalize(n);
}

uint pack8(float4 v) {
    uint4 b = (uint4)round(saturate(v) * 255);
    return b.x | b.y << 8 | b.z << 16 | b.w << 24;
}

float4 unpack8(uint v) {
    return float4(v & 255, v >> 8 & 255, v >> 16 & 255, v >> 24) / 255;
}

// A point of the shape is 16 bytes:
//   the distance from the eye, below 0 for the sky
//   how it faces, in 16 bits each
//   the colour of the ground and how open the point is to the sky
//   how the ground around it faces, how much lies on it (snow), and what it is
static const uint POINT_SIZE = 16;
static const float LAND = 0;
static const float WATER = 1;
