// The shape pipeline: rounded rectangles, strokes, and soft shadows.
// 1:1 HLSL SM 5.0 port of `shaders/shape.metal`.

struct ShapeInstance {
    float2 origin;     // device px, top-left
    float2 size;       // device px
    float  radius;     // corner radius, 0 = square
    float  strokeW;    // 0 = fill only
    uint   fill;       // RGBA8 sRGB, straight alpha
    uint   strokeCol;  // RGBA8 sRGB
    uint   birthMs;
    uint   anim;       // kind:8 | param:24
    uint   squareCorners;
    uint   _pad;
};

StructuredBuffer<ShapeInstance> shapes : register(t0);

cbuffer ShapeUniforms : register(b0) {
    float2 viewport;
    uint   timeMs;
    float  ditherPhase;
};

cbuffer ShapeDrawOffset : register(b1) {
    uint  baseInstance;
    uint3 _basePad;
};

Texture2D<float> blueNoise : register(t1);
SamplerState ditherSmp : register(s0);

#define ANIM_NONE        0u
#define ANIM_PULSE       1u
#define ANIM_BRAILLE     6u
#define ANIM_SLIDE       10u
#define ANIM_SOFT_SHADOW 13u

static const float ROW_EASE_RATE     = 11.0f;
static const float SLIDE_SETTLED_PX  = 0.05f;
static const float BRAILLE_PERIOD_MS = 850.0f;

float animAlpha(uint anim, uint tMs) {
    uint kind = anim & 0x7fu;
    if (kind == ANIM_NONE) {
        return 1.0f;
    }
    if (kind == ANIM_PULSE) {
        return 0.3f + 0.65f * abs(sin(float(tMs) / 620.0f));
    }
    if (kind == ANIM_BRAILLE) {
        float k = float((anim >> 8u) & 0xffu);
        float phase = frac(float(tMs) / BRAILLE_PERIOD_MS - k / 8.0f);
        float f = 1.0f - phase;
        return 0.1f + 0.85f * f * f * f;
    }
    return 1.0f;
}

float2 animOffset(uint anim, uint birthMs, uint tMs) {
    uint kind = anim & 0x7fu;
    if (kind == ANIM_SLIDE) {
        int packed = int((anim >> 8u) & 0xffffu) - 32768;
        float age = float(tMs - birthMs) / 1000.0f;
        float remaining = float(packed) * exp(-ROW_EASE_RATE * age);
        return float2(0.0f, abs(remaining) < SLIDE_SETTLED_PX ? 0.0f : remaining);
    }
    return float2(0.0f, 0.0f);
}

struct ShapeOut {
    float4 position      : SV_Position;
    nointerpolation uint   anim          : TEXCOORD0;
    nointerpolation float  ditherPhase   : TEXCOORD1;
    float4 fill          : COLOR0;
    float4 stroke        : COLOR1;
    float2 local         : TEXCOORD2;
    float2 halfSize      : TEXCOORD3;
    float  radius        : TEXCOORD4;
    float  strokeW       : TEXCOORD5;
    nointerpolation uint   squareCorners : TEXCOORD6;
};

float sdRoundBox(float2 p, float2 halfSize, float r) {
    float2 q = abs(p) - halfSize + r;
    return min(max(q.x, q.y), 0.0f) + length(max(q, float2(0.0f, 0.0f))) - r;
}

float coverage(float d) {
    return clamp(0.5f - d / max(fwidth(d), 1e-5f), 0.0f, 1.0f);
}

float srgbToLinear1(float c) {
    return (c <= 0.04045f)
        ? (c / 12.92f)
        : pow(max((c + 0.055f) / 1.055f, 0.0f), 2.4f);
}

float3 srgbToLinear(float3 c) {
    return float3(srgbToLinear1(c.r), srgbToLinear1(c.g), srgbToLinear1(c.b));
}

float4 unpackSrgb(uint packed) {
    float4 c = float4(float((packed >> 24u) & 0xFFu),
                      float((packed >> 16u) & 0xFFu),
                      float((packed >>  8u) & 0xFFu),
                      float( packed         & 0xFFu)) / 255.0f;
    return float4(srgbToLinear(c.rgb), c.a);
}

ShapeOut offscreen() {
    ShapeOut outVert;
    outVert.position = float4(0.0f, 0.0f, 2.0f, 1.0f);
    outVert.anim = ANIM_NONE;
    outVert.ditherPhase = 0.0f;
    outVert.fill = float4(0.0f, 0.0f, 0.0f, 0.0f);
    outVert.stroke = float4(0.0f, 0.0f, 0.0f, 0.0f);
    outVert.local = float2(0.0f, 0.0f);
    outVert.halfSize = float2(0.0f, 0.0f);
    outVert.radius = 0.0f;
    outVert.strokeW = 0.0f;
    outVert.squareCorners = 0u;
    return outVert;
}

ShapeOut shape_vertex(uint vid : SV_VertexID, uint iid : SV_InstanceID) {
    ShapeInstance s = shapes[iid + baseInstance];

    if (s.size.x <= 0.0f || s.size.y <= 0.0f) {
        return offscreen();
    }

    float2 corner = float2(float(vid & 1u), float((vid >> 1u) & 1u));
    float2 halfSize = s.size * 0.5f;

    bool isSoftShadow = (s.anim & 0x7fu) == ANIM_SOFT_SHADOW;
    float blurPx = isSoftShadow ? float((s.anim >> 8u) & 0x00ffffffu) / 16.0f : 0.0f;

    float2 local = (corner - 0.5f) * (s.size + blurPx * 2.0f);
    float2 centre = s.origin + halfSize + animOffset(s.anim, s.birthMs, timeMs);
    float2 p = centre + local;

    ShapeOut outVert;
    outVert.position = float4(p.x / viewport.x * 2.0f - 1.0f,
                              1.0f - p.y / viewport.y * 2.0f,
                              0.0f, 1.0f);
    float pulse = animAlpha(s.anim, timeMs);
    outVert.fill = unpackSrgb(s.fill);
    outVert.fill.a *= pulse;
    outVert.stroke = unpackSrgb(s.strokeCol);
    outVert.stroke.a *= pulse;
    outVert.strokeW = max(s.strokeW, 0.0f);
    outVert.local = local;
    outVert.halfSize = halfSize;
    outVert.radius = clamp(s.radius, 0.0f, min(halfSize.x, halfSize.y));
    outVert.squareCorners = s.squareCorners;
    outVert.anim = s.anim;
    outVert.ditherPhase = ditherPhase;
    return outVert;
}

float4 shape_fragment(ShapeOut input) : SV_Target {
    uint kind = input.anim & 0x7fu;
    uint q = (input.local.x > 0.0f ? 1u : 0u) | (input.local.y > 0.0f ? 2u : 0u);
    float r = ((input.squareCorners & (1u << q)) != 0u) ? 0.0f : input.radius;
    float d = sdRoundBox(input.local, input.halfSize, r);

    float4 base = input.fill;

    float fillA;
    if (kind == ANIM_SOFT_SHADOW) {
        float blur = max(float((input.anim >> 8u) & 0x00ffffffu) / 16.0f, 1e-4f);
        fillA = base.a * (1.0f - smoothstep(0.0f, blur, d));
        float2 bn = (input.position.xy + input.ditherPhase) / 64.0f;
        float n = blueNoise.SampleLevel(ditherSmp, bn, 0.0f) - 0.5f;
        fillA = clamp(fillA + n / 255.0f, 0.0f, 1.0f);
    } else {
        fillA = base.a * coverage(d);
    }
    float4 c = float4(base.rgb * fillA, fillA);

    if (input.strokeW > 0.0f) {
        float hw = input.strokeW * 0.5f;
        float strokeA = input.stroke.a * coverage(abs(d + hw) - hw);
        c = float4(input.stroke.rgb * strokeA, strokeA) + c * (1.0f - strokeA);
    }

    return c;
}
