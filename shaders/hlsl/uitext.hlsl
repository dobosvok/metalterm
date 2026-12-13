// UI-size text: pill labels, keycaps, and captions.
// 1:1 HLSL SM 5.0 port of `shaders/uitext.metal`.
// Expects `shaders/hlsl/keypress.hlsli` prepended before compilation.

struct GlyphEntry {
    float2 offset;   // device px from the pen origin; y negative above the baseline
    float2 size;     // device px; zero marks a blank
    float2 uv;       // atlas top-left, normalized
    float2 uvSize;   // atlas size, normalized
};

struct UiGlyphInstance {
    float2 origin;   // device px: pen, x at the left edge, y on the baseline
    uint   glyph;    // bits 0..24 table index, 24..32 atlas slice
    uint   color;    // RGBA8 sRGB
    uint   birthMs;  // when this instance was made, for timed motion
    uint   anim;     // packed animation kind and optional status payload
};

StructuredBuffer<UiGlyphInstance> runs   : register(t0);
StructuredBuffer<GlyphEntry>      glyphs : register(t1);

cbuffer UiTextUniforms : register(b0) {
    float2 viewport;
    float  gammaBoost;
    uint   timeMs;
    uint   keypressVariant;
    float  durationScale;
    float  cellW;
    float  rowH;
    float2 statusBand;
    float  statusRowH;
    float  statusCellW;
};

Texture2D<float>  atlas       : register(t2);
Texture2D<float4> colour      : register(t3);
SamplerState      linearClamp : register(s0);

#define UI_ANIM_ECHO     1u
#define UI_ANIM_KEYPRESS 2u
#define UI_ANIM_STATUS   3u

#define STATUS_STAY      0u
#define STATUS_ENTER     1u
#define STATUS_EXIT      2u

#define STATUS_REFLOW    0u
#define STATUS_SLIDE     1u
#define STATUS_ODOMETER  2u

struct UiTextOut {
    float4 position : SV_Position;
    float2 uv       : TEXCOORD0;
    nointerpolation float  colour : TEXCOORD1;
    float4 color    : COLOR0;
    nointerpolation float2 clipY  : TEXCOORD2;
};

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

UiTextOut offscreen() {
    UiTextOut outVert;
    outVert.position = float4(0.0f, 0.0f, 2.0f, 1.0f);
    outVert.uv = float2(0.0f, 0.0f);
    outVert.colour = 0.0f;
    outVert.color = float4(0.0f, 0.0f, 0.0f, 0.0f);
    outVert.clipY = float2(0.0f, 0.0f);
    return outVert;
}

float easeOutCubic(float p) {
    float q = 1.0f - p;
    return 1.0f - q * q * q;
}

float easeOutBack(float p) {
    float c1 = 1.70158f;
    float c3 = c1 + 1.0f;
    float q = p - 1.0f;
    return 1.0f + c3 * q * q * q + c1 * q * q;
}

UiTextOut ui_text_vertex(uint vid : SV_VertexID, uint iid : SV_InstanceID) {
    UiGlyphInstance g = runs[iid];
    GlyphEntry e = glyphs[g.glyph & 0x00FFFFFFu];

    if (e.size.x <= 0.0f || e.size.y <= 0.0f) {
        return offscreen();
    }

    float2 corner = float2(float(vid & 1u), float((vid >> 1u) & 1u));
    float2 p = g.origin + e.offset + corner * e.size;
    float alpha = 1.0f;
    float warm = 0.0f;
    float2 clipY = float2(0.0f, viewport.y);
    uint animKind = g.anim & 0xFu;

    if (animKind == UI_ANIM_KEYPRESS) {
        float s = max(durationScale, 0.0f);
        float age = float(timeMs - g.birthMs) / 1000.0f;
        if (s > 0.0f) {
            KeypressEntrance k = keypressEntrance(keypressVariant, age, s, cellW, rowH);
            float2 pivot = g.origin + e.offset + e.size * k.anchor;
            p = pivot + (p - pivot) * k.scale + k.offset;
            alpha = k.alpha;
            warm = k.warm;
        }
    } else if (animKind == UI_ANIM_ECHO) {
        if (keypressVariant != KP_ECHO || durationScale <= 0.0f) {
            return offscreen();
        }
        float t = float(timeMs - g.birthMs) / (KP_ECHO_MS * durationScale);
        if (t >= 1.0f) {
            return offscreen();
        }
        float e1 = 1.0f - (1.0f - t) * (1.0f - t);
        float sc = lerp(1.0f, KP_ECHO_SCALE, e1);
        float2 centre = g.origin + e.offset + e.size * 0.5f;
        p = centre + (p - centre) * sc;
        alpha = KP_ECHO_ALPHA * (1.0f - e1);
    } else if (animKind == UI_ANIM_STATUS) {
        uint phase = (g.anim >> 4u) & 0x3u;
        uint mode = (g.anim >> 6u) & 0x3u;
        if (durationScale <= 0.0f) {
            if (phase == STATUS_EXIT) {
                return offscreen();
            }
        } else {
            int deltaFixed = int(g.anim) >> 8;
            float deltaX = float(deltaFixed) / 16.0f;
            float baseMs = (mode == STATUS_SLIDE) ? 320.0f : 380.0f;
            float ageMs = float(timeMs - g.birthMs);
            float progress = ageMs / (baseMs * durationScale);
            if (progress >= 1.0f) {
                if (phase == STATUS_EXIT) {
                    return offscreen();
                }
            } else {
                float all = clamp(progress, 0.0f, 1.0f);
                float leaving = easeOutCubic(clamp(all / 0.52f, 0.0f, 1.0f));
                float arriving = easeOutBack(clamp((all - 0.28f) / 0.72f, 0.0f, 1.0f));

                if (mode == STATUS_REFLOW && phase == STATUS_STAY) {
                    p.x += deltaX * (1.0f - easeOutBack(all));
                } else if (mode == STATUS_SLIDE) {
                    clipY = statusBand;
                    if (phase == STATUS_EXIT) {
                        p.x -= leaving * statusCellW;
                        alpha = 1.0f - leaving;
                    } else if (phase == STATUS_ENTER) {
                        p.x += (1.0f - arriving) * statusCellW;
                        alpha = clamp((all - 0.18f) / 0.52f, 0.0f, 1.0f);
                    }
                } else if (mode == STATUS_ODOMETER) {
                    clipY = float2(g.origin.y - statusRowH * 0.82f,
                                   g.origin.y + statusRowH * 0.20f);
                    if (phase == STATUS_EXIT) {
                        p.y -= leaving * statusRowH;
                    } else if (phase == STATUS_ENTER) {
                        p.y += (1.0f - arriving) * statusRowH;
                    }
                }
            }
        }
    }

    UiTextOut outVert;
    outVert.position = float4(p.x / viewport.x * 2.0f - 1.0f,
                              1.0f - p.y / viewport.y * 2.0f,
                              0.0f, 1.0f);
    outVert.uv = e.uv + corner * e.uvSize;
    outVert.color = unpackSrgb(g.color);
    if (warm > 0.0f) {
        outVert.color.rgb = lerp(outVert.color.rgb, srgbToLinear(KP_HEAT_COLOR), warm);
    }
    outVert.color.a *= alpha;
    outVert.colour = ((g.glyph & 0x01000000u) != 0u) ? 1.0f : 0.0f;
    outVert.clipY = clipY;
    return outVert;
}

float4 ui_text_fragment(UiTextOut input) : SV_Target {
    if (input.position.y < input.clipY.x || input.position.y >= input.clipY.y) {
        return float4(0.0f, 0.0f, 0.0f, 0.0f);
    }
    if (input.colour > 0.5f) {
        return colour.SampleLevel(linearClamp, input.uv, 0.0f) * input.color.a;
    }
    float raw = atlas.SampleLevel(linearClamp, input.uv, 0.0f);
    float cov = (raw > 0.0f) ? pow(raw, gammaBoost) : 0.0f;
    float a = input.color.a * cov;
    return float4(input.color.rgb * a, a);
}
