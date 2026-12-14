// substrate.hlsl -- pass 0, the window material.
// 1:1 HLSL SM 5.0 port of `shaders/substrate.metal`.

#ifndef MT_M_PI_F
#define MT_M_PI_F 3.14159265358979323846f
#endif

cbuffer SubstrateUniforms : register(b0) {
    float2 sizePt;          // window size in points
    float  scale;           // backing scale factor
    uint   material;

    float  gm;              // grain multiplier, slots 2-5
    float  sh;              // sheen multiplier, slots 6-7
    float  materialScale;   // debug only, default 1.0
    float  ditherPhase;     // 16-step golden-ratio sequence

    float4 base0;           // the three retargeted stops, sRGB
    float4 base1;
    float4 base2;
    float4 accent;          // theme accent, sRGB

    float4 geometry;        // cx, cy, rx, ry of the base radial
    float4 ao;              // cx, cy, rx, ry of the corner occlusion
    float2 aoStop;          // inner stop, amount
    float  midStop;
    float  glowGain;

    float2 glowCentrePt;
    float  ceramicAzimuth;  // degrees
    float  ceramicBounce;

    float  carbonTilt;      // degrees
    float  softboxGain;     // 1.0, or 0.7 unfocused
    float2 glassParallax;

    float4 chromeBands;     // titlebar height, dock hairline y, status bar top, hairline thickness

    float  windowAlpha;
    float  barsAlpha;
    float  originPtX;       // pane viewport TopLeftX in points (0 for full-window)
    float  originPtY;       // pane viewport TopLeftY in points (0 for full-window)
};

// ---- tiles ----------------------------------------------------------------

Texture2D<float4> t_blotch      : register(t0);
Texture2D<float4> t_mid         : register(t1);
Texture2D<float4> t_micro       : register(t2);
Texture2D<float4> t_fiberH      : register(t3);
Texture2D<float4> t_fiberV      : register(t4);
Texture2D<float4> t_flake       : register(t5);
Texture2D<float4> t_tooth       : register(t6);
Texture2D<float4> t_brushH      : register(t7);
Texture2D<float4> t_crackle     : register(t8);
Texture2D<float4> t_wood        : register(t9);
Texture2D<float4> t_dustWarm    : register(t10);
Texture2D<float4> t_dustCool    : register(t11);
Texture2D<float4> t_lattice     : register(t12);
Texture2D<float4> t_forgedChop  : register(t13);
Texture2D<float4> t_forgedShard : register(t14);
Texture2D<float4> t_forgedSpec  : register(t15);
Texture2D<float4> t_blue        : register(t16);

SamplerState clampSmp  : register(s0);
SamplerState repeatSmp : register(s1);
SamplerState pointSmp  : register(s2);

// ---- colour ---------------------------------------------------------------

float3 srgb(uint hex) {
    return float3(float((hex >> 16u) & 0xffu),
                  float((hex >> 8u)  & 0xffu),
                  float(hex          & 0xffu)) / 255.0f;
}

float srgb_to_linear1(float c) {
    return (c <= 0.04045f)
        ? (c / 12.92f)
        : pow(max((c + 0.055f) / 1.055f, 0.0f), 2.4f);
}

float3 srgb_to_linear(float3 c) {
    return float3(srgb_to_linear1(c.r), srgb_to_linear1(c.g), srgb_to_linear1(c.b));
}

// ---- gradient geometry ----------------------------------------------------

float gradT_linear(float2 p, float2 S, float degrees) {
    float th = degrees * (MT_M_PI_F / 180.0f);
    float2 d = float2(sin(th), -cos(th));
    float  L = abs(S.x * sin(th)) + abs(S.y * cos(th));
    return 0.5f + dot(p - 0.5f * S, d) / max(L, 1e-4f);
}

float3 stops3(float3 a, float3 b, float3 c, float t, float mid) {
    t = saturate(t);
    return (t < mid) ? lerp(a, b, t / max(mid, 1e-4f))
                     : lerp(b, c, (t - mid) / max(1.0f - mid, 1e-4f));
}

float ramp(float t, float t0, float a0, float t1, float a1) {
    return lerp(a0, a1, saturate((t - t0) / max(t1 - t0, 1e-5f)));
}

float rampStops3(float t, float t0, float a0, float t1, float a1,
                 float t2, float a2) {
    if (t <= t0) return a0;
    if (t <= t1) return ramp(t, t0, a0, t1, a1);
    if (t <= t2) return ramp(t, t1, a1, t2, a2);
    return a2;
}

float rampStops4(float t, float t0, float a0, float t1, float a1,
                 float t2, float a2, float t3, float a3) {
    if (t <= t2) return rampStops3(t, t0, a0, t1, a1, t2, a2);
    if (t <= t3) return ramp(t, t2, a2, t3, a3);
    return a3;
}

float rampStops5(float t, float t0, float a0, float t1, float a1,
                 float t2, float a2, float t3, float a3, float t4, float a4) {
    if (t <= t3) return rampStops4(t, t0, a0, t1, a1, t2, a2, t3, a3);
    if (t <= t4) return ramp(t, t3, a3, t4, a4);
    return a4;
}

float rampStops6(float t, float t0, float a0, float t1, float a1,
                 float t2, float a2, float t3, float a3, float t4, float a4,
                 float t5, float a5) {
    if (t <= t4) return rampStops5(t, t0, a0, t1, a1, t2, a2, t3, a3, t4, a4);
    if (t <= t5) return ramp(t, t4, a4, t5, a5);
    return a5;
}

// ---- blends ---------------------------------------------------------------

float3 over(float3 b, float3 s, float a) { return lerp(b, s, saturate(a)); }

float3 blendOverlay(float3 b, float s, float a) {
    float3 hard = 1.0f - 2.0f * (1.0f - b) * (1.0f - s);
    float3 soft = 2.0f * b * s;
    float3 r = float3((b.x < 0.5f) ? soft.x : hard.x,
                      (b.y < 0.5f) ? soft.y : hard.y,
                      (b.z < 0.5f) ? soft.z : hard.z);
    return lerp(b, r, saturate(a));
}

float3 blendSoftLight(float3 b, float s, float a) {
    float3 poly = ((16.0f * b - 12.0f) * b + 4.0f) * b;
    float3 sq = sqrt(max(b, float3(0.0f, 0.0f, 0.0f)));
    float3 d = float3((b.x <= 0.25f) ? poly.x : sq.x,
                      (b.y <= 0.25f) ? poly.y : sq.y,
                      (b.z <= 0.25f) ? poly.z : sq.z);
    float3 lo = b - (1.0f - 2.0f * s) * b * (1.0f - b);
    float3 hi = b + (2.0f * s - 1.0f) * (d - b);
    float3 r = (s <= 0.5f) ? lo : hi;
    return lerp(b, r, saturate(a));
}

float3 blendMultiply(float3 b, float s, float a) {
    return lerp(b, b * s, saturate(a));
}

float3 blendScreen(float3 b, float s, float a) {
    return lerp(b, 1.0f - (1.0f - b) * (1.0f - s), saturate(a));
}

static const float kTileLuma  = 0.73f;
static const float kTileAlpha = 0.50f;

float3 grainMultiply(float3 b, float2 tile, float opacity, float grainMul) {
    float3 c = blendMultiply(b, tile.g, opacity * grainMul * tile.r);
    float k = kTileAlpha * (1.0f - kTileLuma);
    float dc = (1.0f - opacity * k) / max(1.0f - opacity * grainMul * k, 1e-4f);
    return c * dc;
}

// ---- generated fields -----------------------------------------------------

float weaveBar(float x, float period, float bar, float w) {
    float t = frac(x / period) * period;
    float e = max(w, 1e-3f);
    float a = smoothstep(0.0f, e, t) - smoothstep(bar, bar + e, t);
    return a * saturate(period / max(2.0f * e, 1e-4f) - 1.0f);
}

float2 speckField(float2 p, float pitchPt) {
    float2 m = t_micro.SampleLevel(repeatSmp, p / max(pitchPt, 1e-3f), 0.0f).rg;
    float lin = srgb_to_linear1(m.g);
    float sp = (lin > 0.0f) ? pow(lin, 7.0f) : 0.0f;
    return float2(sp, m.r);
}

float2 blotchUVAt(float2 p, float2 S, float cover) {
    return 0.5f + (p - 0.5f * S) / (cover * (S + 180.0f));
}

float2 blotchUV(float2 p, float2 S) {
    return blotchUVAt(p, S, 1.5f);
}

float2 blotchUVXY(float2 p, float2 S, float2 cover) {
    return 0.5f + (p - 0.5f * S) / (cover * (S + 180.0f));
}

float3 occlude(float3 c, float2 p, float2 S) {
    float t = length((p - ao.xy * S) / (ao.zw * S));
    return c * (1.0f - aoStop.y * saturate((t - aoStop.x) / max(1.0f - aoStop.x, 1e-4f)));
}

float3 occludeTint(float3 c, float2 p, float2 S, float3 tint) {
    float t = length((p - ao.xy * S) / (ao.zw * S));
    return lerp(c, tint, aoStop.y * saturate((t - aoStop.x) / max(1.0f - aoStop.x, 1e-4f)));
}

float3 coatEdges(float3 c, float2 p, float2 S,
                 float topAlpha, float bottomAlpha, float3 bottomTint, float fade) {
    float px = 1.0f / max(scale, 1.0f);
    c = over(c, float3(1.0f, 1.0f, 1.0f), topAlpha * step(p.y, px));
    if (fade <= 1.5f) {
        c = over(c, bottomTint, bottomAlpha * step(S.y - px, p.y));
    } else {
        c = over(c, bottomTint, bottomAlpha * (1.0f - saturate((S.y - p.y) / fade)));
    }
    return c;
}

float3 baseBody(float2 p, float2 S) {
    float t = length((p - geometry.xy * S) / (geometry.zw * S));
    return stops3(base0.rgb, base1.rgb, base2.rgb, t, midStop);
}

float3 baseBodyLinear(float2 p, float2 S) {
    float t = gradT_linear(p, S, geometry.x);
    return stops3(base0.rgb, base1.rgb, base2.rgb, t, midStop);
}

// ---- the twenty-one materials ---------------------------------------------

float3 anodisedObsidian(float2 p) {
    float2 S = sizePt;
    float3 c = baseBody(p, S);

    float2 bl = t_blotch.SampleLevel(clampSmp, blotchUV(p, S), 0.0f).rg;
    c = blendSoftLight(c, bl.g, 0.42f * gm * bl.r);

    float2 fh = t_fiberH.SampleLevel(repeatSmp, p / (float2(300.0f, 240.0f) * materialScale), 0.0f).rg;
    c = blendSoftLight(c, fh.g, 0.06f * gm * fh.r);
    float2 fv = t_fiberV.SampleLevel(repeatSmp, p / (float2(240.0f, 300.0f) * materialScale), 0.0f).rg;
    c = blendSoftLight(c, fv.g, 0.05f * gm * fv.r);

    float2 md = t_mid.SampleLevel(repeatSmp, p / (220.0f * materialScale), 0.0f).rg;
    c = blendOverlay(c, md.g, 0.08f * gm * md.r);
    float2 mg = t_micro.SampleLevel(repeatSmp, p / (128.0f * materialScale), 0.0f).rg;
    c = blendOverlay(c, mg.g, 0.075f * gm * mg.r);

    float ts = gradT_linear(p, S, 118.0f);
    c = over(c, srgb(0xf0f0fcu), sh * softboxGain * lerp(0.032f, 0.0f, saturate(ts / 0.40f)));

    float tg = length((p - glowCentrePt) / (float2(0.58f, 0.42f) * S));
    float ga = rampStops3(tg, 0.0f, 0.055f, 0.46f, 0.012f, 0.74f, 0.0f) * glowGain;
    c = over(c, accent.rgb, sh * ga);

    return occlude(c, p, S);
}

float3 darkCeramic(float2 p) {
    float2 S = sizePt;
    float3 c = baseBody(p, S);

    float2 bl = t_blotch.SampleLevel(clampSmp, blotchUV(p, S), 0.0f).rg;
    c = blendSoftLight(c, bl.g, 0.30f * gm * bl.r);

    float t1 = gradT_linear(p, S, ceramicAzimuth);
    c = over(c, srgb(0xeef2ffu),
             sh * softboxGain
                 * rampStops4(t1, 0.06f, 0.0f, 0.26f, 0.05f, 0.44f, 0.012f, 0.62f, 0.0f));

    float t2 = 1.0f - p.y / S.y;
    c = over(c, srgb(0xe2d8c9u),
             sh * lerp(0.028f, 0.0f, saturate(t2 / 0.26f)) * ceramicBounce);

    float2 mg = t_micro.SampleLevel(repeatSmp, p / (128.0f * materialScale), 0.0f).rg;
    c = blendOverlay(c, mg.g, 0.045f * gm * mg.r);

    return occlude(c, p, S);
}

float3 carbonSurface(float2 p) {
    float2 S = sizePt;
    float3 c = baseBody(p, S);

    float2 fu = 0.5f + (p - 0.5f * S) / (float2(1.65f, 1.45f) * (S + 120.0f));
    float2 fk = t_flake.SampleLevel(clampSmp, fu, 0.0f).rg;
    c = blendOverlay(c, fk.g, 0.17f * gm * fk.r);

    float2 bl = t_blotch.SampleLevel(clampSmp, blotchUV(p, S), 0.0f).rg;
    c = blendSoftLight(c, bl.g, 0.42f * gm * bl.r);

    float2 fv = t_fiberV.SampleLevel(repeatSmp, p / (float2(260.0f, 320.0f) * materialScale), 0.0f).rg;
    c = blendSoftLight(c, fv.g, 0.06f * gm * fv.r);
    float2 mg = t_micro.SampleLevel(repeatSmp, p / (128.0f * materialScale), 0.0f).rg;
    c = blendOverlay(c, mg.g, 0.075f * gm * mg.r);

    float tl = gradT_linear(p, S, 122.0f + carbonTilt);
    float a  = lerp(0.030f, 0.0f, saturate(tl / 0.34f))
             + lerp(0.0f, 0.016f, saturate((tl - 0.70f) / 0.30f));
    c = over(c, srgb(0xe2ecffu), sh * softboxGain * a);

    return occlude(c, p, S);
}

float3 smokedGlass(float2 p) {
    float2 S = sizePt;
    float3 c = baseBody(p, S);

    float2 bl = t_blotch.SampleLevel(clampSmp, blotchUV(p, S), 0.0f).rg;
    c = blendSoftLight(c, bl.g, 0.34f * gm * bl.r);

    float2 q = p + glassParallax * 0.004f * S;

    float t1 = gradT_linear(q, S, 128.0f);
    c = over(c, srgb(0xcee0ffu),
             sh * softboxGain * rampStops3(t1, 0.0f, 0.055f, 0.22f, 0.012f, 0.40f, 0.0f));

    float t2 = gradT_linear(q, S, 300.0f);
    c = over(c, srgb(0xe2d8c9u), sh * lerp(0.030f, 0.0f, saturate(t2 / 0.26f)));

    float rim = saturate(1.0f - min(min(p.x, S.x - p.x), min(p.y, S.y - p.y)) / 24.0f);
    c = over(c, srgb(0xcee0ffu), sh * 0.012f * rim);

    float px = 1.0f / max(scale, 1.0f);
    c = over(c, float3(1.0f, 1.0f, 1.0f), sh * 0.07f * step(p.y, px));
    c = over(c, float3(1.0f, 1.0f, 1.0f), sh * 0.03f * step(S.y - px, p.y));

    float2 mg = t_micro.SampleLevel(repeatSmp, p / (128.0f * materialScale), 0.0f).rg;
    c = blendOverlay(c, mg.g, 0.04f * gm * mg.r);

    return occlude(c, p, S);
}

float3 obsidianPaper(float2 p) {
    float2 S = sizePt;
    float3 c = baseBody(p, S);

    float2 bl = t_blotch.SampleLevel(clampSmp, blotchUV(p, S), 0.0f).rg;
    c = blendSoftLight(c, bl.g, 0.50f * gm * bl.r);

    float2 fh = t_fiberH.SampleLevel(repeatSmp, p / (float2(300.0f, 240.0f) * materialScale), 0.0f).rg;
    c = blendSoftLight(c, fh.g, 0.11f * gm * fh.r);
    float2 md = t_mid.SampleLevel(repeatSmp, p / (230.0f * materialScale), 0.0f).rg;
    c = blendOverlay(c, md.g, 0.10f * gm * md.r);
    float2 mg = t_micro.SampleLevel(repeatSmp, p / (128.0f * materialScale), 0.0f).rg;
    c = blendOverlay(c, mg.g, 0.085f * gm * mg.r);

    float tl = gradT_linear(p, S, 158.0f);
    c = over(c, srgb(0xfff2deu),
             sh * softboxGain * lerp(0.038f, 0.0f, saturate(tl / 0.44f)));

    return occlude(c, p, S);
}

float3 softOled(float2 p) {
    float2 S = sizePt;
    float3 c = baseBody(p, S);

    float td = length((p - float2(0.50f, -0.22f) * S) / (float2(1.50f, 0.88f) * S));
    c = over(c, lerp(srgb(0xc4d2ecu), srgb(0x96a6c4u), saturate(td / 0.42f)),
             sh * softboxGain * rampStops3(td, 0.0f, 0.075f, 0.42f, 0.022f, 0.72f, 0.0f));

    float2 bl = t_blotch.SampleLevel(clampSmp, blotchUV(p, S), 0.0f).rg;
    c = blendSoftLight(c, bl.g, 0.26f * gm * bl.r);
    float2 mg = t_micro.SampleLevel(repeatSmp, p / (128.0f * materialScale), 0.0f).rg;
    c = blendOverlay(c, mg.g, 0.05f * gm * mg.r);

    float px = 1.0f / max(scale, 1.0f);
    c = over(c, float3(1.0f, 1.0f, 1.0f), sh * 0.05f * step(p.y, 1.5f * px));

    return occlude(c, p, S);
}

float3 volcanicStone(float2 p) {
    float2 S = sizePt;
    float3 c = baseBody(p, S);

    float2 bl = t_blotch.SampleLevel(clampSmp, blotchUV(p, S), 0.0f).rg;
    c = blendSoftLight(c, bl.g, 0.56f * gm * bl.r);
    float2 md = t_mid.SampleLevel(repeatSmp, p / (210.0f * materialScale), 0.0f).rg;
    c = blendOverlay(c, md.g, 0.13f * gm * md.r);

    float2 sp = speckField(p, 128.0f * materialScale);
    c = blendScreen(c, sp.x, 0.30f * gm * sp.y);

    float2 mg = t_micro.SampleLevel(repeatSmp, p / (128.0f * materialScale), 0.0f).rg;
    c = blendOverlay(c, mg.g, 0.07f * gm * mg.r);

    float tl = gradT_linear(p, S, 104.0f);
    c = over(c, srgb(0xe8ecf8u),
             sh * softboxGain * lerp(0.026f, 0.0f, saturate(tl / 0.52f)));

    return occlude(c, p, S);
}

float3 graphiteFabric(float2 p, float2 fw) {
    float2 S = sizePt;
    float3 c = baseBody(p, S);

    float2 bl = t_blotch.SampleLevel(clampSmp, blotchUV(p, S), 0.0f).rg;
    c = blendSoftLight(c, bl.g, 0.44f * gm * bl.r);

    float wx = fw.x;
    float wy = fw.y;
    float warp = weaveBar(p.x, 3.0f * materialScale, 1.0f * materialScale, wx);
    float weft = weaveBar(p.y, 3.0f * materialScale, 1.0f * materialScale, wy);
    c = over(c, float3(1.0f, 1.0f, 1.0f), 0.022f * 0.90f * gm * warp);
    c = over(c, float3(0.0f, 0.0f, 0.0f), 0.16f  * 0.90f * gm * weft);

    float2 fh = t_fiberH.SampleLevel(repeatSmp, p / (float2(280.0f, 220.0f) * materialScale), 0.0f).rg;
    c = blendSoftLight(c, fh.g, 0.08f * gm * fh.r);
    float2 fv = t_fiberV.SampleLevel(repeatSmp, p / (float2(220.0f, 280.0f) * materialScale), 0.0f).rg;
    c = blendSoftLight(c, fv.g, 0.07f * gm * fv.r);
    float2 mg = t_micro.SampleLevel(repeatSmp, p / (128.0f * materialScale), 0.0f).rg;
    c = blendOverlay(c, mg.g, 0.06f * gm * mg.r);

    float td = length((p - float2(0.50f, 0.08f) * S) / (float2(0.90f, 0.70f) * S));
    c = over(c, srgb(0xeeeef8u),
             sh * softboxGain * lerp(0.030f, 0.0f, saturate(td / 0.68f)));

    return occlude(c, p, S);
}

float3 liquidGraphite(float2 p) {
    float2 S = sizePt;
    float3 c = baseBody(p, S);

    float2 bl = t_blotch.SampleLevel(clampSmp, blotchUVXY(p, S, float2(2.50f, 1.25f)), 0.0f).rg;
    c = blendSoftLight(c, bl.g, 0.42f * gm * bl.r);
    c = blendSoftLight(c, bl.g, 0.22f * gm * bl.r);

    float ts = gradT_linear(p, S, 96.0f);
    c = over(c, float3(1.0f, 1.0f, 1.0f),
             sh * softboxGain
                 * rampStops6(ts, 0.0f, 0.012f, 0.22f, 0.004f, 0.40f, 0.0f,
                              0.62f, 0.009f, 0.84f, 0.002f, 1.0f, 0.011f));

    float2 fu = 0.5f + (p - 0.5f * S) / (float2(1.65f, 1.45f) * (S + 120.0f));
    float2 fk = t_flake.SampleLevel(clampSmp, fu, 0.0f).rg;
    c = blendOverlay(c, fk.g, 0.09f * gm * fk.r);
    float2 mg = t_micro.SampleLevel(repeatSmp, p / (128.0f * materialScale), 0.0f).rg;
    c = blendOverlay(c, mg.g, 0.06f * gm * mg.r);

    c = over(c, srgb(0xe8eeffu), sh * lerp(0.038f, 0.0f, saturate(ts / 0.30f)));
    c = over(c, srgb(0xe2d8c9u), sh * 0.022f * saturate((ts - 0.66f) / 0.34f));

    return occlude(c, p, S);
}

float3 softTouchPolymer(float2 p) {
    float2 S = sizePt;
    float3 c = baseBody(p, S);

    float2 bl = t_blotch.SampleLevel(clampSmp, blotchUV(p, S), 0.0f).rg;
    c = blendSoftLight(c, bl.g, 0.40f * gm * bl.r);

    float2 md = t_mid.SampleLevel(repeatSmp, p / (190.0f * materialScale), 0.0f).rg;
    c = blendOverlay(c, md.g, 0.14f * gm * md.r);
    float2 mg = t_micro.SampleLevel(repeatSmp, p / (128.0f * materialScale), 0.0f).rg;
    c = blendOverlay(c, mg.g, 0.11f * gm * mg.r);

    float2 sp = speckField(p, 145.0f * materialScale);
    c = blendScreen(c, sp.x, 0.10f * gm * sp.y);

    float tb = length((p - float2(0.34f, 1.00f) * S) / (float2(1.20f, 0.80f) * S));
    c = over(c, srgb(0xffe2beu),
             sh * softboxGain * lerp(0.045f, 0.0f, saturate(tb / 0.62f)));

    return occlude(c, p, S);
}

float3 meteoriteSteel(float2 p) {
    float2 S = sizePt;
    float3 c = baseBody(p, S);

    float2 lu = 0.5f + (p - 0.5f * S) / (float2(1.72f, 1.58f) * (S + 80.0f));
    float2 lt = t_lattice.SampleLevel(clampSmp, lu, 0.0f).rg;
    c = blendOverlay(c, lt.g, 0.13f * gm * lt.r);

    float2 bl = t_blotch.SampleLevel(clampSmp, blotchUV(p, S), 0.0f).rg;
    c = blendSoftLight(c, bl.g, 0.40f * gm * bl.r);
    float2 mg = t_micro.SampleLevel(repeatSmp, p / (128.0f * materialScale), 0.0f).rg;
    c = blendOverlay(c, mg.g, 0.07f * gm * mg.r);

    float tp = gradT_linear(p, S, 57.0f);
    c = over(c, srgb(0xd6e4ffu),
             sh * softboxGain
                 * rampStops4(tp, 0.04f, 0.0f, 0.24f, 0.05f, 0.38f, 0.008f, 0.58f, 0.0f));
    float tc = gradT_linear(p, S, 237.0f);
    c = over(c, srgb(0xffd6b4u), sh * lerp(0.02f, 0.0f, saturate(tc / 0.26f)));

    return occlude(c, p, S);
}

float3 nocturneVelvet(float2 p) {
    float2 S = sizePt;
    float3 c = baseBody(p, S);

    float2 fh = t_fiberH.SampleLevel(repeatSmp, p / (float2(300.0f, 200.0f) * materialScale), 0.0f).rg;
    c = blendSoftLight(c, fh.g, 0.055f * gm * fh.r);
    float2 mg = t_micro.SampleLevel(repeatSmp, p / (96.0f * materialScale), 0.0f).rg;
    c = blendOverlay(c, mg.g, 0.075f * gm * mg.r);
    float2 bl = t_blotch.SampleLevel(clampSmp, blotchUV(p, S), 0.0f).rg;
    c = blendSoftLight(c, bl.g, 0.50f * gm * bl.r);

    float3 graze = srgb(0xe2dcffu);
    float tl = length((p - float2(-0.06f, 0.50f) * S) / (float2(0.46f, 1.20f) * S));
    c = over(c, graze, sh * softboxGain * lerp(0.038f, 0.0f, saturate(tl / 0.70f)));
    float tr = length((p - float2(1.06f, 0.50f) * S) / (float2(0.46f, 1.20f) * S));
    c = over(c, graze, sh * softboxGain * lerp(0.030f, 0.0f, saturate(tr / 0.70f)));
    float tb = length((p - float2(0.50f, 1.10f) * S) / (float2(0.96f, 0.62f) * S));
    c = over(c, srgb(0xe0d4ffu), sh * lerp(0.042f, 0.0f, saturate(tb / 0.66f)));

    return occlude(c, p, S);
}

float3 slateVellum(float2 p) {
    float2 S = sizePt;
    float3 c = baseBody(p, S);

    float2 md = t_mid.SampleLevel(repeatSmp, p / (200.0f * materialScale), 0.0f).rg;
    c = blendOverlay(c, md.g, 0.085f * gm * md.r);
    float2 mg = t_micro.SampleLevel(repeatSmp, p / (128.0f * materialScale), 0.0f).rg;
    c = blendOverlay(c, mg.g, 0.07f * gm * mg.r);

    float tl = gradT_linear(p, S, 140.0f);
    c = over(c, srgb(0xe8eeffu),
             sh * softboxGain * lerp(0.026f, 0.0f, saturate(tl / 0.42f)));
    c = occlude(c, p, S);

    float tv = gradT_linear(p, S, 168.0f);
    c = over(c, float3(1.0f, 1.0f, 1.0f), rampStops3(tv, 0.0f, 0.042f, 0.46f, 0.012f, 1.0f, 0.005f));
    c = blendOverlay(c, mg.g, 0.06f * gm * mg.r);

    return coatEdges(c, p, S, 0.10f, 0.40f, float3(0.0f, 0.0f, 0.0f), 102.0f);
}

float3 forgedCarbon(float2 p) {
    float2 S = sizePt;
    float3 c = baseBody(p, S);

    float matScale = max(materialScale, 1e-3f);
    float chop = t_forgedChop.SampleLevel(pointSmp, p / (600.0f * matScale), 0.0f).g;
    c = blendOverlay(c, chop, 0.20f * gm);
    float chop2 = t_forgedChop.SampleLevel(
        pointSmp, (p - float2(173.0f, 89.0f) * matScale) / (787.0f * matScale), 0.0f).g;
    c = blendOverlay(c, chop2, 0.12f * gm);
    float shard = t_forgedShard.SampleLevel(pointSmp, p / (340.0f * matScale), 0.0f).g;
    c = blendOverlay(c, shard, 0.16f * gm);

    float glint = t_forgedSpec.SampleLevel(pointSmp, p / (271.0f * matScale), 0.0f).r;
    float3 glintColour = float3(0.97f, 0.97f, 0.98f);
    float3 screened = 1.0f - (1.0f - c) * (1.0f - glintColour);
    c = lerp(c, screened, saturate(0.05f * gm * glint));

    float2 bl = t_blotch.SampleLevel(clampSmp, blotchUV(p, S), 0.0f).rg;
    c = blendSoftLight(c, bl.g, 0.13f * gm * bl.r);

    float2 mg = t_micro.SampleLevel(repeatSmp, p / (128.0f * materialScale), 0.0f).rg;
    c = blendOverlay(c, mg.g, 0.06f * gm * mg.r);

    float tg = gradT_linear(p, S, 168.0f);
    c = over(c, srgb(0xe8eefau), sh * softboxGain
             * rampStops3(tg, 0.0f, 0.05f, 0.16f, 0.012f, 0.34f, 0.0f));

    float ts = length((p - float2(0.62f, -0.10f) * S) / (float2(0.62f, 0.34f) * S));
    c = over(c, srgb(0xf0f5ffu), sh * lerp(0.035f, 0.0f, saturate(ts / 0.70f)));

    float tc = gradT_linear(p, S, 300.0f);
    c = over(c, srgb(0xd2e0ffu), sh * lerp(0.014f, 0.0f, saturate(tc / 0.22f)));

    c = coatEdges(c, p, S, 0.08f, 0.40f, float3(0.0f, 0.0f, 0.0f), 106.0f);

    return occlude(c, p, S);
}

float3 urushiNightfall(float2 p) {
    float2 S = sizePt;
    float3 c = baseBody(p, S);

    float3 tint = lerp(accent.rgb, float3(1.0f, 1.0f, 1.0f), 0.48f);

    float2 dfar = t_dustWarm.SampleLevel(repeatSmp, p / (300.0f * materialScale), 0.0f).rg;
    c = over(c, tint, 0.40f * gm * dfar.g);
    float2 dnear = t_dustWarm.SampleLevel(repeatSmp, p / (148.0f * materialScale), 0.0f).rg;
    c = over(c, tint, 0.26f * gm * dnear.r);

    float2 mg = t_micro.SampleLevel(repeatSmp, p / (128.0f * materialScale), 0.0f).rg;
    c = blendOverlay(c, mg.g, 0.06f * gm * mg.r);

    float t1 = gradT_linear(p, S, 128.0f);
    c = over(c, srgb(0xfff0e1u),
             sh * rampStops3(t1, 0.0f, 0.05f, 0.18f, 0.01f, 0.40f, 0.0f));
    float t2 = gradT_linear(p, S, 310.0f);
    c = over(c, srgb(0xffe2beu), sh * lerp(0.022f, 0.0f, saturate(t2 / 0.22f)));

    c = coatEdges(c, p, S, 0.10f, 0.425f, float3(0.0f, 0.0f, 0.0f), 115.0f);

    return occlude(c, p, S);
}

float3 charredOak(float2 p) {
    float2 S = sizePt;
    float3 c = baseBody(p, S);

    float2 wd = t_wood.SampleLevel(repeatSmp, p / (float2(280.0f, 340.0f) * materialScale), 0.0f).rg;
    c = blendSoftLight(c, wd.g, 0.12f * gm * wd.r);
    float2 ck = t_crackle.SampleLevel(repeatSmp, p / (200.0f * materialScale), 0.0f).rg;
    c = blendOverlay(c, ck.g, 0.10f * gm * ck.r);

    float2 bl = t_blotch.SampleLevel(clampSmp, blotchUV(p, S), 0.0f).rg;
    c = blendSoftLight(c, bl.g, 0.46f * gm * bl.r);
    float2 mg = t_micro.SampleLevel(repeatSmp, p / (128.0f * materialScale), 0.0f).rg;
    c = blendOverlay(c, mg.g, 0.085f * gm * mg.r);

    float tl = gradT_linear(p, S, 152.0f);
    c = over(c, srgb(0xfff0deu), sh * lerp(0.026f, 0.0f, saturate(tl / 0.42f)));

    float te = length((p - float2(0.50f, 1.12f) * S) / (float2(1.10f, 0.60f) * S));
    c = over(c, srgb(0xff9650u), sh * lerp(0.035f, 0.0f, saturate(te / 0.64f)));

    return occlude(c, p, S);
}

float3 deepField(float2 p) {
    float2 S = sizePt;
    float3 c = baseBody(p, S);

    float tn = length((p - float2(0.70f, -0.12f) * S) / (float2(1.20f, 0.74f) * S));
    c = over(c, lerp(srgb(0x7e92ceu), srgb(0x6070a8u), saturate(tn / 0.40f)),
             rampStops3(tn, 0.0f, 0.085f, 0.40f, 0.024f, 0.68f, 0.0f));

    float2 dfar = t_dustCool.SampleLevel(repeatSmp, p / (420.0f * materialScale), 0.0f).rg;
    c = over(c, srgb(0xe0eaffu), 0.30f * gm * dfar.g);
    float2 dnear = t_dustCool.SampleLevel(repeatSmp, p / (170.0f * materialScale), 0.0f).rg;
    c = over(c, srgb(0xe0eaffu), 0.32f * gm * dnear.r);

    float2 mg = t_micro.SampleLevel(repeatSmp, p / (128.0f * materialScale), 0.0f).rg;
    c = blendOverlay(c, mg.g, 0.04f * gm * mg.r);

    return occlude(c, p, S);
}

// ---- the four light materials ---------------------------------------------

float3 boneChina(float2 p) {
    float2 S = sizePt;
    float3 c = baseBody(p, S);

    float2 bl = t_blotch.SampleLevel(clampSmp, blotchUV(p, S), 0.0f).rg;
    c = blendSoftLight(c, bl.g, 0.28f * gm * bl.r);

    float2 mg = t_micro.SampleLevel(repeatSmp, p / (128.0f * materialScale), 0.0f).rg;
    c = grainMultiply(c, mg, 0.05f, gm);

    float tl = gradT_linear(p, S, 158.0f);
    c = over(c, float3(1.0f, 1.0f, 1.0f), sh * rampStops3(tl, 0.0f, 0.72f, 0.26f, 0.14f, 0.48f, 0.0f));

    c = occludeTint(c, p, S, srgb(0x7a664eu));
    return coatEdges(c, p, S, 0.90f, 0.10f, srgb(0x78644eu), 56.0f);
}

float3 coldPressed(float2 p) {
    float2 S = sizePt;
    float3 c = baseBody(p, S);

    float2 th = t_tooth.SampleLevel(repeatSmp, p / (120.0f * materialScale), 0.0f).rg;
    c = grainMultiply(c, th, 0.085f, gm);
    float2 md = t_mid.SampleLevel(repeatSmp, p / (230.0f * materialScale), 0.0f).rg;
    c = grainMultiply(c, md, 0.07f, gm);
    float2 mg = t_micro.SampleLevel(repeatSmp, p / (128.0f * materialScale), 0.0f).rg;
    c = grainMultiply(c, mg, 0.06f, gm);

    float tl = gradT_linear(p, S, 150.0f);
    c = over(c, float3(1.0f, 1.0f, 1.0f), sh * ramp(tl, 0.0f, 0.50f, 0.40f, 0.0f));

    return occludeTint(c, p, S, srgb(0x545a62u));
}

float3 sunlitAlabaster(float2 p) {
    float2 S = sizePt;
    float3 c = baseBody(p, S);

    float2 bl = t_blotch.SampleLevel(clampSmp, blotchUVAt(p, S, 1.75f), 0.0f).rg;
    c = grainMultiply(c, bl, 0.40f, gm);

    float2 th = t_tooth.SampleLevel(repeatSmp, p / (120.0f * materialScale), 0.0f).rg;
    c = grainMultiply(c, th, 0.05f, gm);

    float tg = length((p - float2(0.16f, 0.04f) * S) / (float2(0.74f, 0.62f) * S));
    float ga = rampStops3(tg, 0.0f, 0.55f, 0.44f, 0.16f, 0.68f, 0.0f);
    float3 warm = lerp(srgb(0xffdea0u), srgb(0xffe6b4u), saturate(tg / 0.44f));
    c = over(c, warm, sh * ga);

    float2 mg = t_micro.SampleLevel(repeatSmp, p / (128.0f * materialScale), 0.0f).rg;
    c = grainMultiply(c, mg, 0.04f, gm);

    return occludeTint(c, p, S, srgb(0x927a4cu));
}

float3 brushedAluminium(float2 p) {
    float2 S = sizePt;
    float3 c = baseBodyLinear(p, S);

    float2 br = t_brushH.SampleLevel(repeatSmp, float2(0.5f / 6.0f, p.y / (26.0f * materialScale)), 0.0f).rg;
    c = grainMultiply(c, br, 0.14f, gm);

    float2 mg = t_micro.SampleLevel(repeatSmp, p / (128.0f * materialScale), 0.0f).rg;
    c = grainMultiply(c, mg, 0.05f, gm);

    float tl = gradT_linear(p, S, 96.0f);
    float a = rampStops5(tl, 0.04f, 0.80f, 0.26f, 0.10f, 0.48f, 0.0f, 0.64f, 0.0f, 0.96f, 0.42f);
    c = over(c, float3(1.0f, 1.0f, 1.0f), sh * a);

    c = occludeTint(c, p, S, srgb(0x4a5664u));
    return coatEdges(c, p, S, 0.95f, 0.12f, srgb(0x4a5664u), 1.0f);
}

// ---- chrome ---------------------------------------------------------------

float3 chromeOver(float3 c, float2 p) {
    float titlebarH = chromeBands.x;
    float dockRuleY = chromeBands.y;
    float statusTop = chromeBands.z;
    float hair      = chromeBands.w;

    bool   light  = (material >= 17u);
    float3 tint   = light ? float3(0.0f, 0.0f, 0.0f) : float3(1.0f, 1.0f, 1.0f);
    float  aTitle = light ? 0.032f : 0.025f;
    float  aRule  = light ? 0.090f : 0.055f;
    float  aDock  = light ? 0.080f : 0.050f;
    float  aStat  = light ? 0.045f : 0.160f;
    float  aStatR = light ? 0.090f : 0.055f;

    if (p.y < titlebarH) {
        c = over(c, tint, aTitle);
    }
    if (p.y >= statusTop) {
        c = over(c, float3(0.0f, 0.0f, 0.0f), aStat);
    }
    if (p.y >= titlebarH && p.y < titlebarH + hair) {
        c = over(c, tint, aRule);
    }
    if (p.y >= statusTop && p.y < statusTop + hair) {
        c = over(c, tint, aStatR);
    }
    if (p.y >= dockRuleY && p.y < dockRuleY + hair) {
        c = over(c, tint, aDock);
    }
    return c;
}

// ---- entry points ---------------------------------------------------------

float4 substrate_vertex(uint vid : SV_VertexID) : SV_Position {
    float2 p = float2(float((vid << 1u) & 2u), float(vid & 2u));
    return float4(p * 2.0f - 1.0f, 0.0f, 1.0f);
}

float4 substrate_fragment(float4 position : SV_Position) : SV_Target {
    float2 p = position.xy / max(scale, 1.0f) - float2(originPtX, originPtY);
    float2 fw = fwidth(p);

    float3 c;
    switch (material) {
        case 1u:  c = darkCeramic(p);      break;
        case 2u:  c = carbonSurface(p);    break;
        case 3u:  c = smokedGlass(p);      break;
        case 4u:  c = obsidianPaper(p);    break;
        case 5u:  c = softOled(p);         break;
        case 6u:  c = volcanicStone(p);    break;
        case 7u:  c = graphiteFabric(p, fw); break;
        case 8u:  c = liquidGraphite(p);   break;
        case 9u:  c = softTouchPolymer(p); break;
        case 10u: c = meteoriteSteel(p);   break;
        case 11u: c = urushiNightfall(p);  break;
        case 12u: c = charredOak(p);       break;
        case 13u: c = nocturneVelvet(p);   break;
        case 14u: c = deepField(p);        break;
        case 15u: c = slateVellum(p);      break;
        case 16u: c = forgedCarbon(p);     break;
        case 17u: c = boneChina(p);        break;
        case 18u: c = coldPressed(p);      break;
        case 19u: c = sunlitAlabaster(p);  break;
        case 20u: c = brushedAluminium(p); break;
        default:  c = anodisedObsidian(p); break;
    }

    c = chromeOver(c, p);

    float2 bn = (position.xy + ditherPhase) / 64.0f;
    float  d  = t_blue.SampleLevel(pointSmp, bn, 0.0f).r - 0.5f;
    c += d / 255.0f;

    float a = clamp(windowAlpha, 0.0f, 1.0f);
    if (barsAlpha != windowAlpha) {
        float barsA = clamp(barsAlpha, 0.0f, 1.0f);
        float titlebarH = chromeBands.x;
        float statusTop = chromeBands.z;
        float hair = chromeBands.w;
        bool inTitlebar = (titlebarH > 0.0f) && (p.y < titlebarH + hair);
        bool inStatus = (p.y >= statusTop);
        if (inTitlebar || inStatus) {
            a = barsA;
        }
    }
    return float4(srgb_to_linear(saturate(c)) * a, a);
}
