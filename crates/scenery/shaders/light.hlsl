// The third pass: the light of one moment on the shape, and the sky over it.
#include "common.hlsli"
#include "rock.hlsli"

cbuffer Piece : register(b0) {
    uint2 corner;
    uint strip;
    uint samples;
    float2 size;
    float2 unused;
};

// light.rs writes these in this order.
cbuffer Light : register(b1) {
    // Towards the sun, and how far the sky has turned since midnight, in radians.
    float4 sun;
    // Towards what throws the shadows, and how much light the sky is covered to give.
    float4 key;
    float4 key_color;
    float4 top;
    float4 middle;
    float4 low;
    float4 fog;       // w: how thick
    float4 glow;
    float4 ambient;
    float4 cloud;     // the lit side of clouds; w: how much of the sky they cover
    float4 disc;      // the colour of the sun's disc; w: how much of it shows
    float4 moon;      // towards the moon; w: its age from 0 to 1, below 0 while it is down
    float4 night;     // stars, the Milky Way, aurora, a shooting star
    float4 air;       // exposure, falling snow, falling rain, how much snow lies
    float4 chance;    // the clouds of the day, birds, a plane's trail, a light in the distance
};

ByteAddressBuffer points : register(t1);
RWByteAddressBuffer picture : register(u0);

// Dry air is clearer.
#if SCENE == VOLCANO
static const float HAZE = .30;
#elif SCENE == CANYON
static const float HAZE = .26;
#elif SCENE == COAST
static const float HAZE = .24;
#elif SCENE == FOREST
static const float HAZE = .42;
#elif SCENE == PILLARS
static const float HAZE = 1.5;
#elif SCENE == FJORD
static const float HAZE = .45;
#elif SCENE == GLACIER || SCENE == BASALT
static const float HAZE = .22;
#else
static const float HAZE = .55;
#endif

#if SEA
// How rough the water is, its own colour, and that of what stands in it.
#if SCENE == FJORD
static const float WAVES = .34;
static const float3 DEPTHS = float3(.008, .036, .042);
static const float3 MIRRORED = float3(.17, .18, .14);
#elif SCENE == GLACIER
static const float WAVES = .26;
static const float3 DEPTHS = float3(.008, .050, .068);
static const float3 MIRRORED = float3(.62, .74, .80);
#elif SCENE == BASALT
static const float WAVES = 1.35;
static const float3 DEPTHS = float3(.012, .034, .042);
static const float3 MIRRORED = float3(.10, .10, .10);
#else
static const float WAVES = 1;
static const float3 DEPTHS = float3(.010, .042, .052);
static const float3 MIRRORED = float3(.22, .20, .17);
#endif
#endif

float shadow(float3 p, float3 l) {
    // The height map is coarser here than the one the shape was made with.
    float under = min(p.y - height(p.xz), 0);
    float r = 1, t = .04;
    [loop] for (int i = 0; i < 46; i++) {
        float3 q = p + l * t;
        float h = q.y - height(q.xz) - under;
        r = min(r, 9 * h / t);
        if (r < 0 || q.y > 7.5 || t > 22) break;
        t += clamp(h * .6, .05, .9);
    }
    r = saturate(r);
    return r * r * (3 - 2 * r);
}

// How much cloud there is at a point of the ceiling: heaps torn into threads by the wind.
float density(float2 q, int octaves) {
    float2 warp = float2(fbm(q * 1.1 + 4, 3), fbm(q * 1.1 + 9, 3)) - .5;
    float2 p = q + warp * .38;
    float heap = fbm(p * float2(.60, 1.25) + float2(2, 5), octaves);
    float threads = fbm((p + warp * .3) * float2(1.3, 6.5) + 3, octaves);
    float curls = ridges(p * float2(1.8, 3.4) + 7, octaves);
    return heap + .26 * (threads - .5) + .16 * (curls - .45);
}

float3 clouds(float3 d, float3 c, float s) {
    if (cloud.w <= 0) return c;
    float seed = chance.x;
    float2 q = d.xz / (d.y + .13) + float2(seed * 3.7, seed * 1.9);
    float f = density(q, 7);
    // More of them close up from thin veils to a ceiling.
    float from = lerp(.66, -.10, cloud.w), wide = lerp(.26, .52, cloud.w);
    float m = smoothstep(from, from + wide, f);
    if (m <= 0) return c;
    float up = smoothstep(.0, .16, d.y);
    // What stands between here and the sun leaves this side grey.
    float2 to = sun.xz / max(length(sun.xz), .01) * .16;
    float before = smoothstep(from, from + wide * 1.6, density(q + to, 4));
    float thick = smoothstep(from + .10, from + .60, f);
    float shade_ = before * (.35 + .65 * thick);
    float3 lit = lerp(middle.rgb * 1.15, cloud.rgb, .35 + .65 * s * s) * lerp(1.30, .62, shade_);
    // Thin edges glow around the sun.
    lit += glow.rgb * pow(s, 12) * (1 - thick) * .5;
    return lerp(c, lit * (1 - .25 * thick * cloud.w), m * up * lerp(.85, .97, cloud.w));
}

// The sky without its clouds, which is what the air takes its colour from.
float3 air_light(float3 d) {
    float y = max(d.y + .02, 0);
    float3 c = lerp(low.rgb, middle.rgb, 1 - exp(-y * 7.5));
    c = lerp(c, top.rgb, 1 - exp(-y * y * 9));
    float s = saturate(dot(d, sun.xyz));
    c += glow.rgb * (.55 * pow(s, 6) + .9 * pow(s, 40)) * exp(-y * 1.5);
    if (night.z > 0) {
        float2 q = d.xy / (d.z + .2);
        float x = q.x * 1.3 + .5 * noise2(float2(q.x * 1.6, 3 + chance.x));
        [loop] for (int i = 0; i < 2; i++) {
            float base = .20 + .13 * i + .07 * sin(x * 1.7 + .6 + i * 2.1 + chance.x) + .035 * sin(x * 4.1 + 1 + i);
            float v = q.y - base;
            float rays = .35 + .65 * fbm(float2(q.x * 21 + 7 * noise2(float2(q.x * 3, 1 + i)), q.y * .5), 3);
            float m = smoothstep(-.03, .05, v) * exp(-max(v, 0) * (5.5 + i)) * rays * rays;
            m *= .10 + .90 * smoothstep(.25, .75, noise2(float2(q.x * 2.6, 8 + i * 5 + chance.x)));
            c += night.z * m * lerp(float3(.06, .62, .34), float3(.32, .14, .60), smoothstep(.04, .34, v)) * .50;
        }
    }
    return c;
}

float3 sky(float3 d) { return clouds(d, air_light(d), saturate(dot(d, sun.xyz))); }

// What is behind the clouds: stars, the moon and the sun.
float3 beyond(float3 d) {
    float3 o = 0;
    float clear = smoothstep(.02, .30, d.y) * (1 - .97 * smoothstep(.35, .9, cloud.w));
    if (night.x > 0 && clear > 0) {
        // The sky turns around the pole, which stands above the picture on the right.
        float3 pole = normalize(float3(.55, .72, .42));
        float ca = cos(sun.w), sa = sin(sun.w);
        float3 e = d * ca + cross(pole, d) * sa + pole * dot(pole, d) * (1 - ca);
        [loop] for (int k = 0; k < 3; k++) {
            float scale = k == 0 ? 95 : k == 1 ? 190 : 340;
            float3 q = e * scale, i = floor(q);
            float r = hash3(i + k * 91);
            float share = k == 0 ? .9965 : k == 1 ? .990 : .984;
            if (r > share) {
                float3 at = float3(hash3(i + 3), hash3(i + 7), hash3(i + 13)) * .5 + .25;
                float v = pow((r - share) / (1 - share), 3);
                float far = length(q - i - at);
                o += smoothstep(.24 + .14 * v, 0, far) * (.10 + v) * (k == 0 ? 2.2 : 1.1)
                    * lerp(float3(.65, .78, 1), float3(1, .86, .70), hash3(i + 5));
            }
        }
        float3 plane_ = normalize(float3(.62, .35, -.70));
        float off = dot(e, plane_) + .10 * (noise3(e * 3) - .5);
        float band = exp(-off * off * 22);
        float dust = noise3(e * 7) * .55 + noise3(e * 16) * .3 + noise3(e * 35) * .15;
        float lane = smoothstep(.30, .62, noise3(e * 5 + 9) * .6 + dust * .4 + abs(off) * 1.4);
        o += night.y * band * (.25 + .75 * dust) * (.25 + .75 * lane) * float3(.110, .125, .170);
        o *= night.x;
        if (night.w > 0) {
            float2 q = d.xy / d.z, from = float2(-.75 + 1.3 * frac(night.w * 7.1), .42 + .16 * frac(night.w * 3.7));
            float2 along = normalize(float2(frac(night.w * 5.3) > .5 ? 1 : -1, -.45)), r = q - from;
            float x = dot(r, along) / .30, side = abs(dot(r, float2(-along.y, along.x)));
            if (x > 0 && x < 1) o += smoothstep(.0012 * x + .0005, 0, side) * x * x * x * float3(1, 1.05, 1.15) * 1.1;
        }
        o *= clear;
    }
    float veil = 1 - .985 * smoothstep(.45, .85, cloud.w);
    if (moon.w >= 0) {
        const float R = .026;
        float a = acos(clamp(dot(d, moon.xyz), -1, 1));
        if (a < R) {
            float3 right = normalize(cross(float3(0, 1, 0), moon.xyz)), up = cross(moon.xyz, right);
            float2 q = float2(dot(d, right), dot(d, up)) / R;
            float3 n = float3(q, sqrt(saturate(1 - dot(q, q))));
            float turn = moon.w * 6.2832;
            float lit = smoothstep(-.03, .12, dot(n, float3(sin(turn), 0, -cos(turn))));
            float seas = .45 + .75 * smoothstep(.30, .62, fbm(q * 1.7 + 4, 5));
            o += smoothstep(1, .93, a / R) * veil * (lit * seas * float3(1.0, .97, .90) * lerp(.72, .55, smoothstep(0, 8, low.g * 30))
                + .012 * float3(.6, .7, 1));
        }
        float full = .5 - .5 * cos(moon.w * 6.2832);
        o += key_color.rgb * full * veil * exp(-a * 9) * .10 * saturate(1 - low.g * 2);
    }
    if (disc.w > 0) {
        float a = acos(clamp(dot(d, sun.xyz), -1, 1));
        o += disc.rgb * disc.w * veil * (3 * smoothstep(.0165, .0125, a) + .9 * exp(-a * 95) + .20 * exp(-a * 24) + .05 * exp(-a * 7));
    }
    return o;
}

#if SEA
float3 water(float3 p, float3 way, float t, float shore) {
    // Waves run towards the coast; far ones blur into a rough sheet.
    float2 w = p.xz, e = float2(.004 + .0016 * t, 0);
    float amount = .030 * WAVES / (1 + t * .05);
    #define WAVE(q) (fbm((q) * float2(.9, 2.6) + chance.x, 4) + .34 * ridges((q) * float2(2.1, 5.2) + 3 + chance.x, 5) + .10 * fbm((q) * 14, 3))
    float h0 = WAVE(w);
    float2 slope = float2(WAVE(w + e) - h0, WAVE(w + e.yx) - h0) / e.x * amount * (1 + 2.2 * air.z);
    float3 n = normalize(float3(-slope.x, 1, -slope.y));
    float3 r = reflect(way, n);
    r.y = abs(r.y);
    float fresnel = .02 + .98 * pow(1 - saturate(dot(n, -way)), 5);
    fresnel *= lerp(1, .72, saturate(t / 40));
    float3 mirror = sky(normalize(float3(r.x, max(r.y, .02), r.z)));
    // What stands on the shore is in the water too, longer than it is.
    float3 l = normalize(float3(way.x + slope.x * .5, -way.y + .015, way.z));
    float s = 1, q = .15;
    [loop] for (int i = 0; i < 56; i++) {
        float3 at = p + l * q;
        float h = at.y - height(at.xz);
        if (h < -.03) s = 0;
        if (s == 0 || q > 40) break;
        // Along the water it stays low over it, and has to get ahead all the same.
        q += clamp(h * .5, .04 + .07 * q, 1.2);
    }
    mirror = lerp(MIRRORED * (ambient.rgb + key_color.rgb * .06), mirror, s);
    float3 body = DEPTHS * (ambient.rgb * 2.2 + key_color.rgb * .35 * saturate(key.y + .1))
        + shore * float3(.020, .055, .050) * (ambient.rgb * 2 + key_color.rgb * .5 * saturate(key.y));
    float3 c = lerp(body, mirror, saturate(fresnel));
    float glint = pow(saturate(dot(normalize(key.xyz - way), n)), 420 / (1 + t * .12));
    c += key_color.rgb * glint * 1.6 * (1 - .9 * cloud.w * cloud.w);
    float surf = smoothstep(.55, .95, shore + .35 * fbm(w * 5 + chance.x, 4) - .2) * smoothstep(.35, .6, fbm(w * 11, 4));
#if SCENE == FJORD || SCENE == GLACIER
    // No swell reaches in here.
    surf *= .12;
#endif
    surf = max(surf, WAVES * .55 * smoothstep(.66, .80, h0 * .8) * smoothstep(18, 4, t) * (.15 + air.z));
    c = lerp(c, (ambient.rgb * 1.1 + key_color.rgb * .45 * saturate(key.y + .1)) * .8, saturate(surf));
    return c;
}
#endif

#if SCENE == VOLCANO
// From dull red to yellow.
float3 molten(float heat) {
    float h = heat * heat;
    return float3(2.6, .62, .05) * h + float3(1.4, 1.5, .28) * h * h * h;
}

// Smoke that rises out of the crater and leans with the wind.
float3 smoke(float3 way, float3 c) {
    float2 q = way.xy / way.z, from = float2(CRATER.x, CRATER.y - EYE + .05) / CRATER.z;
    float v = q.y - from.y;
    if (v < -.02) return c;
    float up = max(v, 0);
    float lean = .55 * pow(up, 1.35) * (1 + .5 * sin(chance.x * .7));
    float wide = .026 + .30 * up;
    float2 r = float2((q.x - from.x - lean) / wide, up / wide);
    // Billows: round heaps on larger ones, which grow as they rise.
    float2 puff = float2((q.x - from.x) * 5 - lean * 4, up * 5) / (1 + 1.2 * up) + float2(3, -9 * chance.x);
    float2 warp = float2(fbm(puff, 5), fbm(puff + 7, 5)) - .5;
    float heaps = 0, part = .5;
    float2 at = puff * 1.5 + warp * .9;
    [loop] for (int i = 0; i < 6; i++) {
        heaps += part * (1 - abs(2 * noise2(at + i * 5.1) - 1));
        at = turned(at) * 2.1;
        part *= .52;
    }
    float edge = abs(r.x + warp.x * 1.5) + 1.1 * (.52 - heaps);
    float m = smoothstep(1.05, .62, edge) * smoothstep(-.02, .01, v) * smoothstep(.9, .1, up);
    m *= .95 * (1 - .4 * smoothstep(.15, .7, up));
    if (m <= 0) return c;
    // Lit from the side of the sun, dark on the other and in its folds.
    float side = dot(normalize(float2(sun.x, .35)), normalize(float2(r.x + warp.x * 1.5, .9)));
    float3 body = float3(.40, .39, .40) * (middle.rgb * .5 + ambient.rgb * 1.4 + low.rgb * .25)
        + key_color.rgb * .16 * saturate(.35 + .65 * side);
    body *= lerp(.45, 1.15, smoothstep(.25, .75, heaps));
    body += float3(1.2, .30, .05) * exp(-up * 17) * (.2 + .9 * heaps) * lerp(.30, .75, night.x);
    return lerp(c, body, m);
}
#endif

float3 land(float3 p, float3 way, float t, uint4 raw) {
    float4 paint = unpack8(raw.z), rest = unpack8(raw.w);
    int2 f = int2((int)(raw.y << 16) >> 16, (int)raw.y >> 16);
    float3 n = unfold(f / 32767.0), broad = unfold(rest.xy * 2 - 1);
    float3 rock = paint.rgb * paint.rgb;
    float open = paint.w, cover = rest.z, px = .001 * t;
    // Snow: always on the mountains, elsewhere after it has fallen.
#if SCENE == MOUNTAINS || SCENE == VOLCANO || SCENE == FJORD || SCENE == GLACIER
    float line_ = lerp(.725, .575, air.w);
    float snow = smoothstep(line_ - .075, line_ + .065, cover);
    float3 white = float3(.72, .78, .86);
#else
    float line_ = lerp(1.05, .60, air.w);
    float snow = air.w > .02 ? smoothstep(line_ - .06, line_ + .06, cover) : 0;
    float3 white = float3(.66, .71, .78);
#endif
    white *= lerp(.62, 1, smoothstep(1.6, 9, t)) * (.86 + .28 * fbm(p.xz * float2(.9, 2.2) + 2, 4));
    // Wet ground is darker.
    float3 color = lerp(rock * (1 - .35 * air.z), white, snow);
    float direct = saturate(dot(n, key.xyz));
    float lit = dot(broad, key.xyz) > -.15 ? shadow(p + broad * .0012 * t + float3(0, .006, 0), key.xyz) : 0;
    if (t < 48 && direct > 0 && lit > 0) {
        float r = 1, q = .0022 * t;
        float under = min(surface(p + n * .0012 * t, px * 2), 0);
        [loop] for (int i = 0; i < 13; i++) {
            float d = surface(p + n * .0012 * t + key.xyz * q, px * 2) - under;
            r = min(r, 10 * d / q + .25);
            if (r < 0) break;
            q *= 1.42;
        }
        lit *= smoothstep(0, 1, r);
    }
    float around = saturate(dot(broad, normalize(float3(sun.x, .25, sun.z))));
    float3 bounce = ambient.rgb * .35 * (1 - n.y) * lerp(rock * 2, white, snow);
    float through = snow * .10 * max(dot(broad, key.xyz) + .35, 0);
#if SCENE == FOREST || SCENE == PILLARS
    through += .10 * max(dot(way, key.xyz), 0);
#endif
    float3 c = color * (key_color.rgb * (direct * lit * 1.12 + through * (.3 + .7 * lit))
        + (ambient.rgb * (.55 + .45 * n.y) * 1.15 + bounce) * open + glow.rgb * around * .10 * open);
    float rim = pow(1 - saturate(dot(n, -way)), 4);
    c += snow * key_color.rgb * rim * .22 * lit * pow(saturate(dot(way, key.xyz)), 2);
#if SCENE == VOLCANO
    float3 bed = stream(p.xz);
    float heat = rest.w;
    // What glows lights the ground beside it.
    float beside = exp(-max(bed.x - .8, 0) * bed.z * 9) * lerp(1, .45, bed.y) * smoothstep(2, .5, bed.x * bed.z);
    c += color * float3(1, .27, .045) * beside * .55 * (.4 + .6 * open);
    // The eye adapts: by day the same fire is dimmer.
    c += molten(heat) * lerp(.55, 1, night.x);
#endif
#if SCENE == GLACIER
    // Light that has gone through the ice.
    c += (1 - snow) * rest.w * 2.2 * color * color * float3(.5, 1.0, 1.25) * (ambient.rgb * 1.2 + key_color.rgb * (.10 + .25 * lit));
#elif SCENE == BASALT
    float3 up_ = reflect(way, normalize(float3(n.x * .12, 1, n.z * .12)));
    c = lerp(c, sky(normalize(float3(up_.x, max(up_.y, .03), up_.z))), rest.w * 2.2 * (.10 + .75 * pow(1 - saturate(-way.y), 3)));
#endif
    if (chance.w > 0) {
        // A tent with a lamp in it, on the plain below.
        float3 at = float3(1.9, .12, 8.2);
        at.y = max(height(at.xz), 0) + .045;
        float3 to = at - p;
        c += color * float3(1, .52, .18) * chance.w * .020 / (dot(to, to) + .02) * (.3 + .7 * saturate(dot(n, normalize(to))));
    }
    return c;
}

float3 shade(float2 at, uint4 raw) {
    float3 way = ray(at, size), eye = float3(0, EYE, 0);
    float t = asfloat(raw.x);
    float3 c;
    if (t < 0) {
        c = sky(way);
        float3 stars = beyond(way);
        c += stars;
#if SCENE == VOLCANO
        c = smoke(way, c);
#endif
        float2 q = way.xy / way.z;
        if (chance.z > 0) {
            // A plane's trail, sharp at its head and wide at its tail.
            float2 from = float2(-.9 + frac(chance.z * 3.3), .30 + .22 * frac(chance.z * 7.7)), along = normalize(float2(1, .16 + .2 * frac(chance.z * 5)));
            float2 r = q - from;
            float x = dot(r, along) / .7, side = abs(dot(r, float2(-along.y, along.x)));
            if (x > 0 && x < 1)
                c = lerp(c, cloud.rgb * 1.1 + middle.rgb * .3, smoothstep(.0012 + .0065 * (1 - x), 0, side)
                    * smoothstep(0, .25, x) * smoothstep(1, .985, x) * (.16 + .5 * x * noise2(float2(x * 60, 1))));
        }
        if (chance.y > 0) {
            // A flock in a loose line, each bird a shallow bow.
            [loop] for (int i = 0; i < 13; i++) {
                float k = hash2(float2(i, chance.y * 91)), m = hash2(float2(i + 31, chance.y * 57));
                float2 b = float2(-.62 + frac(chance.y * 5.7) * .9 + i * .021 + .02 * k, .30 + .16 * frac(chance.y * 9.1) + abs(i - 5) * .008 + .015 * m);
                float2 r = (q - b) / (.0065 + .003 * k);
                float bow = abs(r.y - .45 * sqrt(abs(r.x)) + .25 + .3 * m * abs(r.x));
                if (abs(r.x) < 1) c = lerp(c, c * .22, smoothstep(.20, .06, bow * (1 + .5 * abs(r.x))));
            }
        }
    } else {
        float3 p = eye + way * t;
        float4 rest = unpack8(raw.w);
#if SEA
        if (rest.w > .5) c = water(p, way, t, unpack8(raw.z).x);
        else c = land(p, way, t, raw);
#else
        c = land(p, way, t, raw);
#endif
        // In so little light eyes see hardly any colour, and that is blue.
        float blue = .62 * night.x;
#if SCENE == VOLCANO
        blue *= saturate(1 - 6 * max(c.r - c.b, 0));
#endif
        c = lerp(c, dot(c, float3(.21, .72, .07)) * float3(.62, .92, 1.75), blue);
        // Fog lies in the valleys, and all of the air is a little blue.
        const float K = 1.35;
        float dy = way.y, a = exp(-EYE * K);
        float through = abs(dy) < 1e-3 ? a * min(t, 80) : a * (1 - exp(-dy * K * min(t, 80))) / (dy * K);
        float patches = .65 + .7 * fbm(p.xz * .28 + float2(chance.x, 7), 3);
        // What lies close to the eye stays clear.
        float f = 1 - exp(-fog.w * HAZE * through * through / (through + 1.1 * a / .112) * patches);
        float far = 1 - exp(-pow(t * .021, 1.7));
        float3 mist = lerp(fog.rgb, low.rgb, smoothstep(8, 40, t));
        mist += glow.rgb * .55 * pow(saturate(dot(way, normalize(float3(sun.x, clamp(sun.y, -.02, .02), sun.z)))), 18);
        c = lerp(c, mist, saturate(f));
        c = lerp(c, air_light(normalize(float3(way.x, max(way.y, .015), way.z))), far * .88);
        // Bad weather takes the distance away.
        float bad = max(air.y, air.z * .8);
        c = lerp(c, mist, 1 - exp(-t * .020 * bad));
    }
    if (chance.w > 0) {
        float3 lamp = float3(1.9, .12, 8.2);
        lamp.y = max(height(lamp.xz), 0) + .05;
        float3 to = lamp - eye;
        float side = length(cross(way, to)), reach = length(to);
        if (t < 0 || t > reach - .3)
            c += chance.w * float3(1, .55, .2) * (1.6 * smoothstep(.030, .012, side) + .05 * exp(-side * 14));
    }
    return c;
}

// Snow or rain in the air: three sheets of it, nearer ones larger and out of focus.
float3 falling(float2 at, float3 c) {
    float2 q = at / size.y;
    float3 white = ambient.rgb * 1.2 + low.rgb * .5 + key_color.rgb * .04;
    [loop] for (int k = 0; k < 4 && air.y > 0; k++) {
        float scale = k == 0 ? 11 : k == 1 ? 24 : k == 2 ? 48 : 85;
        float2 g = q * scale + float2(q.y * scale * .25 + k * 17, k * 31 + chance.x * 5), i = floor(g);
        float r = hash2(i + k * 7);
        if (r < .40 * air.y) {
            float2 at_ = float2(hash2(i + 3), hash2(i + 7)) * .6 + .2;
            float d = length((g - i - at_) * float2(1, .85)), wide = (.05 + .10 * hash2(i + 11)) * (k == 0 ? 1.1 : 1);
            c = lerp(c, white, smoothstep(wide, wide * (k == 0 ? .1 : .35), d) * (k == 0 ? .28 : .55));
        }
    }
    if (air.z > 0) {
        float2 g = float2(q.x * 150 + q.y * 22, q.y * 5 + 3 * hash2(float2(floor(q.x * 150 + q.y * 22), 3)));
        float r = noise2(g) * noise2(g * float2(2.1, 1.3) + 9);
        c = lerp(c, white * .8, air.z * .16 * smoothstep(.35, .75, r));
    }
    return c;
}

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint2 at = id.xy + corner;
    if (any(at >= (uint2)size)) return;
    float2 up = float2(at.x + .5, size.y - at.y - .5);
    uint pixel = (at.y - strip) * (uint)size.x + at.x;
    float3 sum = 0;
    [loop] for (uint i = 0; i < samples; i++) {
        float2 shift = samples == 1 ? 0 : frac(.5 + i * float2(.7549, .5698)) - .5;
        uint4 raw = points.Load4((pixel * samples + i) * POINT_SIZE);
        float3 c = max(falling(up + shift, shade(up + shift, raw)), 0) * air.x;
        sum += saturate(c * (2.51 * c + .03) / (c * (2.43 * c + .59) + .14));
    }
    float2 v = up / size - .5;
    float3 s = pow(sum / samples * (1 - dot(v, v) * .55), 1 / 2.2);
    s = lerp(s, s * s * (3 - 2 * s), .22);
    // A little grain, or the sky shows steps.
    s += (hash2(up) + hash2(up + 77) - 1) / 255 * 1.3;
    uint4 b = (uint4)round(saturate(float4(s, 1)) * 255);
    picture.Store(pixel * 4, b.z | b.y << 8 | b.x << 16 | b.w << 24);
}
