// The second pass: what each point of the picture shows. Independent of the light, so it is
// computed once for a size of the screen.
#include "common.hlsli"
#include "rock.hlsli"

cbuffer Piece : register(b0) {
    uint2 corner;
    // The first row of the strip in the output.
    uint strip;
    uint samples;
    float2 size;
};

Texture2D<float4> hollows : register(t1);
RWByteAddressBuffer points : register(u0);

static const float FARTHEST = 75;
// Past this the rock's own relief is smaller than a pixel.
static const float FINE = 48;

// How far a ray may go at once near the ground and high over it. A wall is seen by its height
// alone, so a long step goes through a thin one.
#if SCENE == CANYON || SCENE == PILLARS || SCENE == GLACIER || SCENE == BASALT
static const float2 STRIDE = float2(.05, .16);
static const int STEPS = 1800;
#else
static const float2 STRIDE = float2(.25, 100);
static const int STEPS = 1100;
#endif

float ground(float3 p, float t) {
    return t < FINE ? surface(p, .001 * t) : p.y - height(p.xz);
}

float march(float3 eye, float3 way) {
    float t = 1.2, before = t;
    [loop] for (int i = 0; i < STEPS; i++) {
        float3 p = eye + way * t;
        if ((p.y > 9 && way.y > 0) || t > FARTHEST) return -1;
        float h = p.y - height(p.xz), close = .0002 * t, step_;
        if (h < 1.5 && t < FINE) {
            h = surface(p, .001 * t);
            close = .0003 * t;
            step_ = clamp(h * .55, .0006 * t, STRIDE.x * (1 + .05 * t));
        } else {
            step_ = max(min(h * .16, STRIDE.y * (1 + .08 * t)), .0007 * t);
        }
        if (h < close) break;
        before = t;
        t += step_;
    }
    float a = before, b = t;
    [loop] for (int k = 0; k < 10; k++) {
        float m = .5 * (a + b);
        if (ground(eye + way * m, m) < 0) b = m; else a = m;
    }
    return b;
}

float3 facing(float2 p, float e) {
    float a = height(p);
    return normalize(float3(a - height(p + float2(e, 0)), e, a - height(p + float2(0, e))));
}

float3 fine_facing(float3 p, float e, float px) {
    float3 n = 0;
    [loop] for (int i = 0; i < 4; i++) {
        float3 k = float3(i == 0 || i == 3 ? 1 : -1, i > 1 ? 1 : -1, i == 1 || i == 3 ? 1 : -1);
        n += k * surface(p + k * e, px);
    }
    return normalize(n);
}

float grain(float3 p, float scale) {
    return noise3(p * scale) + .5 * noise3(p.zxy * scale * 2.1 + 7);
}

#if SCENE == CANYON || SCENE == VOLCANO || SCENE == BASALT
// Gravel too small for the height map, down to a few pixels. xy: how its stones lean, z: how
// light they are, w: where they are.
float4 gravel(float2 p, float px, float share) {
    float4 g = float4(0, 0, 1, 0);
    float scale = 12;
    [loop] for (int k = 0; k < 5; k++) {
        float seen = smoothstep(2.6, 5.5, 1 / (scale * px));
        if (seen <= 0) break;
        float2 q = p * scale + k * 13.7, i = floor(q);
        [loop] for (int y = -1; y <= 1; y++) [loop] for (int x = -1; x <= 1; x++) {
            float2 c = i + float2(x, y);
            if (hash2(c + 71) > share) continue;
            float2 d = q - c - (float2(hash2(c + 3), hash2(c + 9)) * .8 + .1);
            float a = hash2(c + 5) * 6.28, r = .13 + .30 * pow(hash2(c + 31), 2);
            d = float2(cos(a) * d.x - sin(a) * d.y, (sin(a) * d.x + cos(a) * d.y) * 1.35);
            // Broken stones have corners.
            float e = max(max(abs(d.x), abs(d.y)), (abs(d.x) + abs(d.y)) * .74) / r;
            if (e > 1.4) continue;
            float on = smoothstep(1.05, .85, e);
            // They sit in a dark line where they meet the ground.
            float tone = lerp(1 - .45 * smoothstep(1.4, 1.0, e), .60 + .85 * hash2(c + 23), on);
            float2 back = float2(cos(a) * d.x + sin(a) * d.y, -sin(a) * d.x + cos(a) * d.y);
            g.z = lerp(g.z, tone, seen);
            g.xy = lerp(g.xy, back / r * .9 + (float2(hash2(c + 41), hash2(c + 43)) - .5) * .7, on * seen);
            g.w = max(g.w, on * seen);
        }
        scale *= 2.1;
    }
    return g;
}
#endif

struct Ground {
    float3 color;
    float3 normal;
    float cover;
    float kind;
};

#if SCENE == MOUNTAINS
Ground dress(float3 p, float t, float3 n, float3 broad, float3 ledge, float4 around, bool fine) {
    Ground g;
    float fade = exp(-t * .05), scale = 38 / (1 + t * .12);
    float3 bp = p + .03 * float3(noise3(p * 6), noise3(p * 6 + 9), noise3(p * 6 + 17));
    float b0 = grain(bp, scale);
    float2 e = float2(.35 / scale, 0);
    float3 bump = float3(grain(bp + e.xyy, scale), grain(bp + e.yxy, scale), grain(bp + e.yyx, scale)) - b0;
    float hollow = around.x * .5 + around.y * .9 + around.z * .5;
    g.cover = lerp(broad.y, ledge.y, .58) + .42 * hollow + .20 * (fbm(p.xz * 2.6, 5) - .5)
        + .10 * (b0 - .75) + .0072 * p.y;
    // Snow lies above .68; a stone carries it only on its top.
    float stone = smoothstep(.25, .6, around.w);
    g.cover = lerp(g.cover, .68 + (n.y - .865), stone);
    float snow = smoothstep(.605, .745, g.cover);
    float3 rough = normalize(n - bump * (.12 + .45 * fade));
    float2 w = p.xz;
    float ripples = snow * exp(-t * .10) * smoothstep(.55, .2, p.y + around.w);
    float3 soft = normalize(n + float3(.3, 0, 1) * cos(w.y * 21 + w.x * 7 + 5 * fbm(w * 1.1, 3)) * .16
        * ripples * smoothstep(.30, .65, fbm(w * .8 + 9, 3)) - bump * .10 * fade);
    // Wind crust and small slides.
    float2 s = float2(w.x * .9 + w.y * .4, p.y * 1.2 + w.y * .5);
    float se = .0016 * t, s0 = ridges(s * 3.1, 6);
    float2 slope = float2(ridges((s + float2(se, 0)) * 3.1, 6) - s0, ridges((s + float2(0, se)) * 3.1, 6) - s0) / se;
    soft = normalize(soft - float3(slope.x, 0, slope.y) * .050 * (1 - exp(-26 / t)) * smoothstep(.05, .5, p.y));
    g.normal = normalize(lerp(rough, soft, snow));
    float band = fbm(float2(p.y * 7 + 1.4 * fbm(p.xz * .8, 3), p.x * .35), 5);
    g.color = float3(.085, .083, .090) * (.55 + 1.15 * band)
        * lerp(float3(1.12, 1, .86), float3(.88, .98, 1.14), fbm(p.xz * 1.7 + 20, 4)) * (.55 + .62 * b0);
    float crack = fine ? broken(p, .001 * t) : 0;
    g.color *= lerp(1.7, 1, smoothstep(2, 8, t)) * (.52 + .62 * smoothstep(-.35, .45, crack))
        * (.72 + .56 * noise3(p * float3(9, 3, 9) + crack * 2));
    g.color = lerp(g.color, g.color * float3(1.45, 1.12, .82), .55 * smoothstep(.5, .75, fbm(p.xy * 1.1 + p.z, 4)));
    float3 dust = speckle(p, .0012 * t);
    g.normal = normalize(g.normal + dust * lerp(.75, .20, snow));
    g.color *= 1 + .55 * dust.x;
    g.cover += .055 * dust.y;
    g.kind = LAND;
    return g;
}

#elif SCENE == VOLCANO
Ground dress(float3 p, float t, float3 n, float3 broad, float3 ledge, float4 around, bool fine) {
    Ground g;
    float fade = exp(-t * .05), scale = 38 / (1 + t * .12);
    float3 bp = p + .03 * float3(noise3(p * 6), noise3(p * 6 + 9), noise3(p * 6 + 17));
    float b0 = grain(bp, scale);
    float2 e = float2(.35 / scale, 0);
    float3 bump = float3(grain(bp + e.xyy, scale), grain(bp + e.yxy, scale), grain(bp + e.yyx, scale)) - b0;
    float hollow = around.x * .5 + around.y * .9 + around.z * .5;
    float crack = fine ? broken(p, .001 * t) : 0;
    // Black basalt, ash in the hollows, and red cinder where the steam comes out.
    float ash = smoothstep(.50, .72, fbm(p.xz * .9 + 4, 5) + .5 * hollow + .3 * (broad.y - .8));
    float cinder = smoothstep(.52, .70, fbm(p.xz * float2(.7, .5) + 17, 5) + .05 * (p.y - 3));
    g.color = lerp(float3(.030, .029, .031), float3(.070, .064, .062), smoothstep(.3, .7, fbm(p.xz * 2.1 + p.y, 5)));
    g.color = lerp(g.color, float3(.150, .058, .034), .75 * cinder);
    g.color = lerp(g.color, float3(.130, .120, .115), .65 * ash);
    g.color *= (.55 + .62 * b0) * (.55 + .55 * smoothstep(-.35, .45, crack));
    // The first moss, low down.
    float moss = smoothstep(.55, .70, fbm(p.xz * 1.6 + 31, 5) + .22 * (broad.y - .8)) * smoothstep(1.1, .3, p.y);
    g.color = lerp(g.color, float3(.085, .100, .032) * (.4 + .8 * b0), .55 * moss);
    g.cover = lerp(broad.y, ledge.y, .58) + .42 * hollow + .20 * (fbm(p.xz * 2.6, 5) - .5)
        + .10 * (b0 - .75) + .085 * (p.y - 4.1) - .22 * smoothstep(2.4, .9, p.y);
    float3 s = stream(p.xz);
    // Molten between the plates and all over close to the rim; it cools on its way.
    float bed = smoothstep(.92, .74, s.x);
    float gaps = smoothstep(.10, .55, around.w);
    float fresh = smoothstep(.34, .06, s.y) * (.55 + .45 * noise2(p.xz * float2(9, 3)));
    float vein = noise2(float2(p.z * 2.1, 5));
    // Down the middle it still runs in places.
    float middle_ = smoothstep(.34, .08, s.x + .25 * (noise2(p.xz * 6) - .5)) * smoothstep(.35, .6, vein + .5 * (.55 - s.y))
        * smoothstep(6.5, 8, p.z);
    float flows = max(fresh * (1 - .5 * s.x), middle_ * (.30 + .75 * ridges(p.xz * float2(7, 2.2), 4)));
    float heat = bed * saturate(max(gaps * (.45 + .30 * noise2(p.xz * 3)), flows));
    // Inside of the crater.
    float2 c = p.xz - CRATER.xz;
    heat = max(heat, smoothstep(.62, .30, length(c)) * smoothstep(CRATER.y + .05, CRATER.y - .35, p.y) * .9);
    float near_ = exp(-max(s.x - .9, 0) * 2.2);
    g.cover -= 2 * near_;
    g.color = lerp(g.color, float3(.022, .020, .021) * (.6 + .8 * b0), bed);
    g.normal = normalize(n - bump * (.14 + .45 * fade));
    float flat_ = smoothstep(.70, .90, broad.y) * (1 - bed);
    float4 stones = gravel(p.xz, .001 * t * (1 + .25 * t), .45 * flat_);
    g.color *= lerp(1, stones.z, flat_);
    g.normal = normalize(g.normal + float3(stones.x, 0, stones.y) * stones.w);
    float3 dust = speckle(p, .0012 * t);
    g.normal = normalize(g.normal + dust * .75);
    g.color *= 1 + .55 * dust.x;
    g.kind = heat;
    return g;
}

#elif SCENE == COAST
Ground dress(float3 p, float t, float3 n, float3 broad, float3 ledge, float4 around, bool fine) {
    Ground g;
    float b0 = grain(p, 30 / (1 + t * .12));
    float crack = fine ? broken(p, .001 * t) : 0;
    float band = fbm(float2(p.y * 9 + fbm(p.xz, 3), p.x * .4), 5);
    float lichen = smoothstep(.55, .72, fbm(p.xz * 6 + p.y * 4, 5));
    g.color = lerp(float3(.085, .080, .078), float3(.19, .170, .15), band) * (.5 + .6 * b0);
    g.color = lerp(g.color, float3(.21, .19, .13), .45 * lichen);
    // Cracks are dark, and edges pale from the weather.
    g.color *= .25 + 1.05 * smoothstep(-.32, .40, crack);
    // Grass on what is flat enough and out of reach of the spray.
    float lawn = smoothstep(.74, .80, lerp(broad.y, ledge.y, .55) + .30 * (fbm(p.xz * 7, 6) - .5) + .10 * crack)
        * smoothstep(.28, .6, p.y + .3 * fbm(p.xz * 2, 3));
    float3 grass = lerp(float3(.045, .060, .020), float3(.120, .110, .045), fbm(p.xz * 2.3 + 5, 6)) * (.55 + .55 * b0);
    g.color = lerp(g.color, grass, lawn);
    // Wet and dark with weed at the waterline.
    g.color *= lerp(.32, 1, smoothstep(.03, .16, p.y + .04 * noise2(p.xz * 5)));
    // The same rock as in the mountains, sharp from afar as well.
    float fade = exp(-t * .05), scale = 38 / (1 + t * .12);
    float3 bp = p + .03 * float3(noise3(p * 6), noise3(p * 6 + 9), noise3(p * 6 + 17));
    float c0 = grain(bp, scale);
    float2 e = float2(.35 / scale, 0);
    float3 bump = float3(grain(bp + e.xyy, scale), grain(bp + e.yxy, scale), grain(bp + e.yyx, scale)) - c0;
    g.color *= .55 + .62 * c0;
    g.normal = normalize(n - bump * (.30 + .45 * fade) * lerp(1, .5, lawn));
    float3 dust = speckle(p, .0012 * t);
    g.normal = normalize(g.normal + dust * lerp(.75, .9, lawn));
    g.color *= 1 + .6 * dust.x;
    g.cover = lerp(broad.y, ledge.y, .5) - .08 + .1 * (b0 - .75);
    g.kind = LAND;
    return g;
}

#elif SCENE == CANYON
Ground dress(float3 p, float t, float3 n, float3 broad, float3 ledge, float4 around, bool fine) {
    Ground g;
    float b0 = grain(p, 32 / (1 + t * .12));
    float crack = fine ? broken(p, .001 * t) : 0;
    float y = p.y + .05 * fbm(p.xz * .6, 3);
    float band = fbm(float2(y * 4.2, 1.5 + .12 * p.x), 5), thin = noise2(float2(y * 23, p.x * .3));
    float3 rock = lerp(float3(.24, .075, .036), float3(.50, .215, .105), smoothstep(.25, .75, band));
    rock = lerp(rock, float3(.60, .40, .25), .55 * smoothstep(.62, .80, thin * .5 + band * .5));
    // Dark streaks where water runs down the walls.
    float streak = smoothstep(.55, .8, fbm(float2(p.x * 3.1 + p.z * 2.3, p.y * .35), 4));
    rock *= (1 - .45 * streak * smoothstep(.6, .3, broad.y)) * (.5 + .55 * smoothstep(-.35, .45, crack)) * (.62 + .5 * b0);
    float3 sand = lerp(float3(.40, .165, .075), float3(.56, .29, .155), fbm(p.xz * .8 + 2, 5)) * (.75 + .33 * b0);
    float loose = smoothstep(.80, .93, broad.y);
    // Pale sand has blown into the hollows; between them lie darker crust and gravel, and where
    // the rock is bare it is the rock of the walls.
    float wash = smoothstep(.42, .60, fbm(p.xz * float2(.55, .9) + .8 * fbm(p.xz * .7, 3) + 3, 5));
    sand *= lerp(float3(.66, .58, .55), float3(1.14, 1.16, 1.18), wash);
    float2 pebble = float2(noise2(p.xz * 58), noise2(p.xz * 31 + 7));
    float grit = smoothstep(24, 7, t);
    sand *= 1 + grit * (1 - .6 * wash) * (.75 * (pebble.x - .5) + .55 * (pebble.y - .5));
    float bare = smoothstep(.47, .56, fbm(p.xz * float2(.30, .42) + 21, 4));
    float3 slab = lerp(float3(.36, .165, .090), float3(.52, .30, .175), fbm(p.xz * 2.2 + p.y * 30, 4))
        * (.60 + .55 * b0) * (.8 + .4 * pebble.y);
    sand = lerp(sand, slab, bare * smoothstep(.45, .62, fbm(p.xz * 1.9 + 9, 4) + .25 * (1 - wash)));
    g.color = lerp(rock, sand, loose);
    float4 stones = gravel(p.xz, .001 * t * (1 + .25 * t), (.16 + .34 * (1 - wash)) * loose);
    g.color *= lerp(1, stones.z, loose);
    g.color = lerp(g.color, g.color * float3(.86, .92, 1.02), stones.w);
    // Dry grass, bleached at the tips.
    float tuft = smoothstep(.08, .4, around.w);
    float dry = noise2(p.xz * 1.7 + 40);
    g.color = lerp(g.color, lerp(float3(.27, .175, .080), float3(.52, .38, .205), dry) * (.40 + .85 * noise3(p * 70)), tuft);
    g.normal = normalize(n + (.30 * exp(-t * .06) * lerp(1, .55, loose) + .5 * tuft)
        * (float3(noise3(p * 34), noise3(p * 34 + 5), noise3(p * 34 + 11)) - .5));
    g.normal = normalize(g.normal + float3(stones.x, 0, stones.y) * stones.w * (1 - tuft));
    float3 dust = speckle(p, .0012 * t);
    g.normal = normalize(g.normal + dust * lerp(.65, .50, loose));
    g.color *= 1 + .55 * dust.x;
    g.cover = lerp(broad.y, ledge.y, .55) - .10 + .1 * (b0 - .75);
    g.kind = LAND;
    return g;
}

#elif SCENE == PILLARS
Ground dress(float3 p, float t, float3 n, float3 broad, float3 ledge, float4 around, bool fine) {
    Ground g;
    float b0 = grain(p, 32 / (1 + t * .12)), crack = fine ? broken(p, .001 * t) : 0;
    float y = p.y + .06 * fbm(p.xz * .9, 3);
    float band = fbm(float2(y * 5.2, 1.5 + .2 * p.x), 5), thin = noise2(float2(y * 31, p.x * .5));
    float3 rock = lerp(float3(.150, .125, .105), float3(.355, .285, .215), smoothstep(.25, .75, band));
    rock = lerp(rock, float3(.40, .265, .165), .5 * smoothstep(.50, .72, fbm(p.xy * 1.3 + p.z, 4)));
    rock = lerp(rock, float3(.46, .42, .37), .4 * smoothstep(.62, .80, thin * .5 + band * .5));
    // Dark streaks of water and algae.
    float streak = smoothstep(.48, .72, fbm(float2(p.x * 4.1 + p.z * 3.3, p.y * .45), 5));
    rock *= (1 - .55 * streak) * (.42 + .70 * smoothstep(-.35, .45, crack)) * (.6 + .5 * b0);
    float needles = noise3(p * 30) + .5 * noise3(p * 68);
    float3 tree = lerp(float3(.020, .036, .015), float3(.050, .066, .022), saturate((around.w - .25) / .75))
        * (.35 + .9 * needles) * (.5 + .9 * smoothstep(-.10, .16, -around.x));
    // Bushes hold on to every ledge.
    float bush = smoothstep(.40, .62, ledge.y + .55 * (fbm(p.xz * 5 + p.y * 3, 5) - .5));
    float green = max(smoothstep(.05, .2, around.w) * smoothstep(.10, .30, broad.y + .15), .85 * bush);
    g.color = lerp(rock, tree, green);
    g.normal = normalize(n + (.35 + .2 * green) * exp(-t * .05) * (float3(noise3(p * 40), noise3(p * 40 + 5), noise3(p * 40 + 11)) - .5));
    float3 dust = speckle(p, .0012 * t);
    g.normal = normalize(g.normal + dust * lerp(.7, 1.1, green));
    g.color *= 1 + .7 * dust.x;
    g.cover = lerp(broad.y, ledge.y, .5) - .05 + .1 * (needles - .75);
    g.kind = LAND;
    return g;
}

#elif SCENE == FJORD
Ground dress(float3 p, float t, float3 n, float3 broad, float3 ledge, float4 around, bool fine) {
    Ground g;
    float fade = exp(-t * .05), scale = 38 / (1 + t * .12);
    float3 bp = p + .03 * float3(noise3(p * 6), noise3(p * 6 + 9), noise3(p * 6 + 17));
    float b0 = grain(bp, scale);
    float2 e = float2(.35 / scale, 0);
    float3 bump = float3(grain(bp + e.xyy, scale), grain(bp + e.yxy, scale), grain(bp + e.yyx, scale)) - b0;
    float hollow = around.x * .5 + around.y * .9 + around.z * .5, crack = fine ? broken(p, .001 * t) : 0;
    float band = fbm(float2(p.y * 6 + 1.4 * fbm(p.xz * .8, 3), p.x * .35), 5);
    g.color = float3(.105, .102, .104) * (.50 + 1.2 * band) * (.55 + .62 * b0);
    g.color *= .50 + .66 * smoothstep(-.35, .45, crack);
    // Water runs down the walls and leaves them black.
    float along = p.x * 2.6 + p.z * 2.1;
    float wall = smoothstep(.62, .42, broad.y);
    g.color *= 1 - .5 * wall * smoothstep(.5, .7, fbm(float2(along, p.y * .5), 4));
    float needles = noise3(p * 34) + .5 * noise3(p * 76);
    float meadow = smoothstep(.50, .66, lerp(broad.y, ledge.y, .5) + .5 * (fbm(p.xz * 3, 6) - .5) + .3 * hollow)
        * smoothstep(3.0, 1.9, p.y + 1.1 * (fbm(p.xz * .9 + 3, 4) - .5));
    float3 grass = lerp(float3(.042, .058, .020), float3(.110, .108, .040), fbm(p.xz * 2.3 + 5, 6)) * (.55 + .55 * b0);
    g.color = lerp(g.color, grass, meadow);
    float wood = smoothstep(.05, .2, around.w);
    float3 tree = lerp(float3(.014, .027, .013), float3(.032, .046, .017), saturate((around.w - .25) / .75)) * (.35 + .9 * needles);
    g.color = lerp(g.color, tree, wood);
    g.color *= lerp(.35, 1, smoothstep(.02, .12, p.y + .04 * noise2(p.xz * 5)));
    g.cover = lerp(broad.y, ledge.y, .58) + .42 * hollow + .20 * (fbm(p.xz * 2.6, 5) - .5)
        + .10 * (b0 - .75) + .085 * (p.y - 4.2) - .25 * smoothstep(2.9, 1.7, p.y);
    // A few falls: white threads that widen on their way down.
    float cell = floor(p.z / 3.1), from = 1.9 + 1.2 * hash2(float2(cell, 5));
    float line_ = (cell + .3 + .4 * hash2(float2(cell, 8))) * 3.1;
    float off = abs(p.z - line_ + .10 * sin(p.y * 5 + cell) + .05 * noise2(float2(p.y * 14, cell)));
    float fall = smoothstep(.028 + .020 * (from - p.y), .004, off) * smoothstep(from, from - .15, p.y)
        * step(hash2(float2(cell, 13)), .6) * smoothstep(9, 11, p.z) * step(p.z, 34);
    fall *= smoothstep(.62, .45, broad.y) * step(.12, p.y);
    fall *= .55 + .6 * noise2(float2(p.z * 60, p.y * 9));
    g.color = lerp(g.color, .62, saturate(fall) * .9);
    g.cover -= fall;
    g.normal = normalize(n - bump * (.14 + .45 * fade) * (1 - .6 * wood));
    float3 dust = speckle(p, .0012 * t);
    g.normal = normalize(g.normal + dust * lerp(.75, 1.05, max(wood, meadow)));
    g.color *= 1 + .6 * dust.x;
    g.kind = LAND;
    return g;
}

#elif SCENE == GLACIER
Ground dress(float3 p, float t, float3 n, float3 broad, float3 ledge, float4 around, bool fine) {
    Ground g;
    float fade = exp(-t * .05), scale = 38 / (1 + t * .12);
    float3 bp = p + .03 * float3(noise3(p * 6), noise3(p * 6 + 9), noise3(p * 6 + 17));
    float b0 = grain(bp, scale);
    float2 e = float2(.35 / scale, 0);
    float3 bump = float3(grain(bp + e.xyy, scale), grain(bp + e.yxy, scale), grain(bp + e.yyx, scale)) - b0;
    float hollow = around.x * .5 + around.y * .9 + around.z * .5, crack = fine ? broken(p, .001 * t) : 0;
    float ice = 1 - smoothstep(.2, .6, around.w);
    float band = fbm(float2(p.y * 7 + 1.4 * fbm(p.xz * .8, 3), p.x * .35), 5);
    float3 rock = float3(.085, .083, .090) * (.55 + 1.15 * band) * (.55 + .62 * b0) * (.52 + .62 * smoothstep(-.35, .45, crack));
    // Ice without air in it is blue: in the cracks, at the foot and where a face is fresh.
    float layers = fbm(float2(p.y * 11 + 2 * fbm(p.xz * 1.1, 3), p.x * .6 + p.z * .4), 5);
    float deep = saturate(.35 + 1.1 * (.5 - layers) + 1.6 * max(hollow, 0) - .9 * crack + .5 * smoothstep(.35, .0, p.y)
        + .8 * (fbm(p.xz * .9 + p.y, 4) - .5));
    float3 clear_ = lerp(float3(.50, .62, .69), float3(.070, .28, .41), deep);
    // Dust of many winters.
    clear_ *= 1 - .45 * smoothstep(.60, .74, noise2(float2(p.y * 23 + 3 * fbm(p.xz, 3), 4)) * .6 + layers * .4);
    g.color = lerp(rock, clear_ * (.75 + .3 * b0), ice);
    g.cover = lerp(broad.y, ledge.y, .58) + .42 * hollow + .20 * (fbm(p.xz * 2.6, 5) - .5) + .10 * (b0 - .75)
        + (1 - ice) * .03 * (p.y - 1.5) + ice * .01;
    // Floes are wet at their edges.
    g.cover -= ice * .5 * smoothstep(.035, .012, p.y);
    g.normal = normalize(n - bump * (.10 + .35 * fade) * lerp(1, .55, ice));
    float3 dust = speckle(p, .0012 * t);
    g.normal = normalize(g.normal + dust * lerp(.75, .30, ice));
    g.color *= 1 + lerp(.55, .22, ice) * dust.x;
    g.cover += .055 * dust.y;
    // Below what water has.
    g.kind = .45 * ice;
    return g;
}

#elif SCENE == BASALT
Ground dress(float3 p, float t, float3 n, float3 broad, float3 ledge, float4 around, bool fine) {
    Ground g;
    float fade = exp(-t * .05), scale = 38 / (1 + t * .12);
    float3 bp = p + .03 * float3(noise3(p * 6), noise3(p * 6 + 9), noise3(p * 6 + 17));
    float b0 = grain(bp, scale);
    float2 e = float2(.35 / scale, 0);
    float3 bump = float3(grain(bp + e.xyy, scale), grain(bp + e.yxy, scale), grain(bp + e.yyx, scale)) - b0;
    float crack = fine ? broken(p, .001 * t) : 0;
    float stone = smoothstep(.1, .24, around.w), own = saturate((around.w - .25) / .75);
    float3 rock = lerp(float3(.040, .040, .044), float3(.105, .100, .098), .35 * own + .65 * fbm(p.xz * 3 + p.y * 2, 5));
    // Cooling has cut the columns across as well.
    float size = p.z < 9.5 ? .115 : .21, cut = frac(p.y / (size * 1.9) + own * 7);
    rock *= 1 - .6 * smoothstep(.06, .0, min(cut, 1 - cut)) * smoothstep(.8, .4, n.y) * step(.01, own);
    float lichen = smoothstep(.56, .70, fbm(p.xz * 7 + p.y * 5, 5));
    rock = lerp(rock, float3(.20, .185, .13), .4 * lichen * smoothstep(.25, .6, p.y));
    rock *= (.55 + .62 * b0) * (.6 + .5 * smoothstep(-.35, .45, crack));
    float moss = smoothstep(.62, .80, n.y + .5 * (fbm(p.xz * 4, 5) - .5)) * smoothstep(.75, 1.25, p.y);
    rock = lerp(rock, lerp(float3(.050, .070, .018), float3(.110, .115, .035), fbm(p.xz * 6, 4)) * (.4 + .8 * b0), moss);
    float3 sand = lerp(float3(.022, .022, .025), float3(.052, .050, .050), fbm(p.xz * 1.7 + 4, 6)) * (.65 + .45 * b0);
    float4 pebbles = gravel(p.xz, .001 * t * (1 + .2 * t), .10 + .40 * smoothstep(.45, .62, fbm(p.xz * float2(.7, 1.3) + 8, 4)));
    sand *= lerp(1, pebbles.z * 1.7, pebbles.w);
    g.color = lerp(sand, rock, stone);
    g.color *= lerp(.45, 1, smoothstep(.0, .10, p.y + .04 * noise2(p.xz * 5)));
    // A line of foam the last wave has left.
    float left = smoothstep(.010, .002, abs(p.y - .035 - .022 * (fbm(p.xz * 1.9, 4) - .5) * 2)) * smoothstep(.40, .6, fbm(p.xz * 13, 4));
    g.color = lerp(g.color, .5, .7 * left * (1 - stone));
    g.normal = normalize(n - bump * (.14 + .40 * fade) * lerp(.6, 1, stone));
    g.normal = normalize(g.normal + float3(pebbles.x, 0, pebbles.y) * pebbles.w * (1 - stone));
    float3 dust = speckle(p, .0012 * t);
    g.normal = normalize(g.normal + dust * lerp(.45, .75, stone));
    g.color *= 1 + .55 * dust.x;
    g.cover = lerp(broad.y, ledge.y, .5) - .08 + .1 * (b0 - .75);
    // Wet sand mirrors the sky; below what water has.
    g.kind = .45 * (1 - stone) * (1 - pebbles.w) * smoothstep(.085, .02, p.y + .05 * (fbm(p.xz * .9, 3) - .5));
    return g;
}

#else
Ground dress(float3 p, float t, float3 n, float3 broad, float3 ledge, float4 around, bool fine) {
    Ground g;
    float wood = smoothstep(.05, .2, around.w);
    float needles = noise3(p * 26) + .5 * noise3(p * 60);
    float3 tree = lerp(float3(.014, .027, .013), float3(.032, .046, .017), saturate((around.w - .25) / .75))
        * (.35 + .9 * needles) * (.55 + .9 * smoothstep(-.10, .16, -around.x));
    // A few larches among the firs.
    tree = lerp(tree, float3(.120, .080, .022) * (.4 + .7 * needles), smoothstep(.975, .985, around.w) * .7);
    float3 grass = lerp(float3(.048, .066, .022), float3(.135, .118, .050), fbm(p.xz * 1.4 + 5, 6))
        * (.60 + .25 * needles + .45 * noise2(p.xz * float2(46, 30)));
    float bare = smoothstep(.72, .60, broad.y + .15 * (fbm(p.xz * 4, 4) - .5));
    grass = lerp(grass, float3(.13, .12, .11) * (.4 + .8 * fbm(p.xy * 5 + p.z, 5)), bare);
    g.color = lerp(grass, tree, wood);
    g.normal = normalize(n + .45 * exp(-t * .05) * (float3(noise3(p * 40), noise3(p * 40 + 5), noise3(p * 40 + 11)) - .5));
    float3 dust = speckle(p, .0012 * t);
    g.normal = normalize(g.normal + dust * lerp(.7, 1.1, wood));
    g.color *= 1 + .8 * dust.x;
    g.cover = broad.y * .6 + .32 * n.y - .06 + .1 * (needles - .75);
    g.kind = LAND;
    return g;
}
#endif

void draw(uint2 at, uint index, uint address) {
    float2 shift = samples == 1 ? 0 : frac(.5 + index * float2(.7549, .5698)) - .5;
    // Rows go down, the camera's up.
    float3 way = ray(float2(at.x + .5, size.y - at.y - .5) + shift, size), eye = float3(0, EYE, 0);
    float t = march(eye, way);
    float kind = LAND;
#if SEA
    float sea = way.y < 0 ? -EYE / way.y : 1e6;
    if ((t < 0 || sea < t) && sea < 4000) { t = sea; kind = WATER; }
#endif
    if (t < 0) {
        points.Store4(address, uint4(asuint(-1.0), 0, 0, 0));
        return;
    }
    float3 p = eye + way * t;
    if (kind == WATER) {
        // How far the shore is, for the surf.
        float shore = saturate(1 + min(height(p.xz), 0) * 10);
        points.Store4(address, uint4(asuint(t), 0x7fff7fff, pack8(float4(shore, 0, 0, 1)),
                                     pack8(float4(.5, .5, 0, WATER))));
        return;
    }
    bool fine = t < FINE;
    float px = .001 * t;
    float3 n0 = facing(p.xz, .0011 * t);
    float3 n = fine ? fine_facing(p, .0009 * t, px) : n0;
    float3 ledge = fine ? fine_facing(p, .0034 * t, px * 2.4) : n0;
    float3 broad = facing(p.xz, .035 + .0045 * t);
    // Hollows are darker: how far the surface stands back from open air.
    float open = 1;
    if (fine) {
        float o = 0, w = 1;
        [loop] for (int i = 0; i < 5; i++) {
            float d = .0018 * t * exp2(i * 1.05);
            o += w * max(d - surface(p + n * d, px * 2), 0) / d;
            w *= .72;
        }
        open = clamp(1 - o * .78, .08, 1);
    }
    float4 around = hollows.SampleLevel(smooth_sampler, ground_to_map(p.xz), 0);
    open *= clamp(1 - max(around.x, 0) * .9 - max(around.y, 0) * 1.5 - max(around.z, 0) * 1.5, .16, 1)
        * (.55 + .45 * broad.y);
    Ground g = dress(p, t, n, broad, ledge, around, fine);
    int2 f = (int2)round(fold(g.normal) * 32767);
    points.Store4(address, uint4(asuint(t), (f.x & 0xffff) | f.y << 16,
        pack8(float4(sqrt(saturate(g.color)), open)),
        pack8(float4(fold(broad) * .5 + .5, g.cover, g.kind))));
}

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint2 at = id.xy + corner;
    if (any(at >= (uint2)size)) return;
    [loop] for (uint i = 0; i < samples; i++)
        draw(at, i, (((at.y - strip) * (uint)size.x + at.x) * samples + i) * POINT_SIZE);
}
