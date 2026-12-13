// The Keypress variants -- the ten ways a typed character lands.
//
// 1:1 HLSL SM 5.0 port of `shaders/keypress.h`. Prepended by the D3D11 compiler
// wrapper before `uitext.hlsl` and `cell.hlsl`.

#ifndef MT_M_PI_F
#define MT_M_PI_F 3.14159265358979323846f
#endif

// Order is the wire format -- matches `variants::Keypress`.
#define KP_OFF     0u
#define KP_FADE    1u
#define KP_RISE    2u
#define KP_POP     3u
#define KP_EXTRUDE 4u
#define KP_HEAT    5u
#define KP_ECHO    6u
#define KP_DROP    7u
#define KP_INK     8u
#define KP_SQUEEZE 9u

static const float KP_FADE_DURATION     = 0.110f;
static const float KP_RISE_DURATION     = 0.150f;
static const float KP_RISE_OFFSET       = 5.0f / 24.0f;
static const float KP_POP_DURATION      = 0.150f;
static const float KP_POP_SCALE         = 1.4f;
static const float KP_EXTRUDE_DURATION  = 0.150f;
static const float KP_HEAT_DURATION     = 0.460f;
static const float KP_HEAT_HOLD         = 0.20f;
static const float3 KP_HEAT_COLOR       = float3(1.0f, 0.8157f, 0.6353f);
static const float KP_DROP_DURATION     = 0.190f;
static const float KP_DROP_RISE         = 7.0f / 24.0f;
static const float KP_DROP_SETTLE       = 1.0f / 24.0f;
static const float KP_INK_DURATION      = 0.180f;
static const float KP_INK_ALPHA         = 0.1f;
static const float KP_SQUEEZE_DURATION  = 0.160f;
static const float KP_SQUEEZE_START     = 0.12f;
static const float KP_SQUEEZE_ALPHA     = 0.5f;
static const float KP_ECHO_MS           = 220.0f;
static const float KP_ECHO_ALPHA        = 0.85f;
static const float KP_ECHO_SCALE        = 2.3f;

static const float4 KP_CURVE_EK   = float4(0.2f, 0.85f, 0.25f, 1.0f);
static const float4 KP_CURVE_DROP = float4(0.3f, 1.2f,  0.5f,  1.0f);
static const float4 KP_CURVE_POP  = float4(0.3f, 1.3f,  0.5f,  1.0f);

float kpBezier(float4 c, float t) {
    t = saturate(t);
    if (t <= 0.0f || t >= 1.0f) {
        return t;
    }
    float u = t;
    [unroll]
    for (uint i = 0u; i < 4u; ++i) {
        float v = 1.0f - u;
        float x = 3.0f * v * v * u * c.x + 3.0f * v * u * u * c.z + u * u * u;
        float dx = 3.0f * v * v * c.x + 6.0f * v * u * (c.z - c.x) + 3.0f * u * u * (1.0f - c.z);
        if (abs(dx) < 1e-6f) {
            break;
        }
        u -= (x - t) / dx;
        u = saturate(u);
    }
    float v = 1.0f - u;
    return 3.0f * v * v * u * c.y + 3.0f * v * u * u * c.w + u * u * u;
}

struct KeypressEntrance {
    float  alpha;
    float2 offset;
    float2 scale;
    float2 anchor;
    float  warm;
};

KeypressEntrance keypressIdentity() {
    KeypressEntrance e;
    e.alpha = 1.0f;
    e.offset = float2(0.0f, 0.0f);
    e.scale = float2(1.0f, 1.0f);
    e.anchor = float2(0.5f, 0.5f);
    e.warm = 0.0f;
    return e;
}

KeypressEntrance keypressEntrance(uint kpVariant, float kpAge, float kpScale, float kpCellW, float kpRowH) {
    KeypressEntrance e = keypressIdentity();
    switch (kpVariant) {
        case KP_FADE: {
            e.alpha = saturate(kpAge / (KP_FADE_DURATION * kpScale));
            break;
        }
        case KP_RISE: {
            float p = kpBezier(KP_CURVE_EK, saturate(kpAge / (KP_RISE_DURATION * kpScale)));
            e.alpha = p;
            e.offset.y = (1.0f - p) * KP_RISE_OFFSET * kpRowH;
            break;
        }
        case KP_POP: {
            float t = saturate(kpAge / (KP_POP_DURATION * kpScale));
            e.alpha = lerp(0.35f, 1.0f, saturate(t * 2.0f));
            float sc = lerp(KP_POP_SCALE, 1.0f, kpBezier(KP_CURVE_POP, t));
            e.scale = float2(sc, sc);
            break;
        }
        case KP_EXTRUDE: {
            float p = kpBezier(KP_CURVE_EK, saturate(kpAge / (KP_EXTRUDE_DURATION * kpScale)));
            e.alpha = p;
            e.offset.x = (1.0f - p) * kpCellW;
            break;
        }
        case KP_HEAT: {
            float p = saturate(kpAge / (KP_HEAT_DURATION * kpScale));
            e.warm = 1.0f - smoothstep(KP_HEAT_HOLD, 1.0f, p);
            break;
        }
        case KP_DROP: {
            float t = saturate(kpAge / (KP_DROP_DURATION * kpScale));
            float p = kpBezier(KP_CURVE_DROP, t);
            e.alpha = saturate(t * 3.0f);
            e.offset.y = (lerp(-KP_DROP_RISE, 0.0f, p)
                       + KP_DROP_SETTLE * sin(saturate(t / 0.72f) * MT_M_PI_F) * (1.0f - t)) * kpRowH;
            break;
        }
        case KP_INK: {
            float t = saturate(kpAge / (KP_INK_DURATION * kpScale));
            e.alpha = lerp(KP_INK_ALPHA, 1.0f, kpBezier(KP_CURVE_EK, t));
            break;
        }
        case KP_SQUEEZE: {
            float t = saturate(kpAge / (KP_SQUEEZE_DURATION * kpScale));
            float p = kpBezier(KP_CURVE_EK, t);
            e.alpha = lerp(KP_SQUEEZE_ALPHA, 1.0f, p);
            e.scale = float2(lerp(KP_SQUEEZE_START, 1.0f, p), 1.0f);
            e.anchor = float2(0.0f, 0.5f);
            break;
        }
        default: break;
    }
    return e;
}
