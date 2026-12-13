// The text grid: command gutter, cell backgrounds, decoration rules, and glyphs.
// 1:1 HLSL SM 5.0 port of `shaders/cell.metal`.
// Expects `shaders/hlsl/keypress.hlsli` prepended before compilation.

cbuffer Uniforms : register(b0) {
    float2 viewport;
    float  padX;
    float  cellW;
    float  cellH;
    float  baseline;
    float  gammaBoost;
    uint   cols;

    uint   timeMs;
    float  intensity;
    uint   flagsMask;

    uint   themeBg;
    uint   themeDim;
    uint   themeAccent;
    uint   themeError;
    uint   themeSuccess;
    float  gutterX;
    float  gutterWidth;
    uint   semanticEventMs;
    uint   semanticBlock;
    uint   semanticPhase;

    uint   keypressVariant;
    float  durationScale;

    float  underlineY;
    float  strikeY;
    float  ruleThickness;
    uint   cellCount;
    float  reflowP;

    uint   typedRow;
    uint   typedColFrom;
    uint   typedColTo;
    uint   typedMs;

    float  blinkAlpha;
    float  bleedRight;
    uint   ulColours;

    uint   gutterRunning;
    uint   gutterSuccess;
    uint   gutterError;
    uint   commandStatusPulse;
    uint   commandStatusPulseStartedMs;
    uint   commandStatusEntranceStartedMs;
};

cbuffer CellDrawOffset : register(b1) {
    uint  baseInstance;
    uint3 _basePad;
};

#define CF_UNDERLINE              (1u << 5)
#define CF_STRIKE                 (1u << 6)
#define CF_DIM                    (1u << 10)
#define CF_OVERLINE               (1u << 14)
#define CF_ULSTYLE                (0x7u << 11)
#define CF_BLINK                  (1u << 15)
#define COMMAND_STATUS_PULSE      0xFFFEu
#define COMMAND_STATUS_TEXT       0xFFFDu

static const float COMMAND_STATUS_ENTRANCE_SECONDS = 0.180f;

#define UL_SINGLE 1u
#define UL_DOUBLE 2u
#define UL_CURLY  3u
#define UL_DOTTED 4u
#define UL_DASHED 5u

static const float UL_BAND   = 3.0f;
static const float DIM_ALPHA = 0.55f;

#define FX_BLOCKS      (1u << 4)
#define FX_DEPTH       (1u << 5)

#define RF_PROMPT      (1u << 0)
#define RF_OUTPUT      (1u << 2)
#define RF_RUNNING     (1u << 3)
#define RF_FAILED      (1u << 4)
#define RF_COMPLETE    (1u << 5)
#define RF_FOCUSED     (1u << 6)
#define RF_DIMMED      (1u << 7)
#define ROW_META_SHIFT 16u

// 20 bytes: flags in low 16 bits, prevCol in high 16 bits (little-endian).
struct CellInstance {
    uint glyph;
    uint fg;
    uint bg;
    uint birthMs;
    uint flagsPrevCol;
};

struct GlyphEntry {
    float2 offset;
    float2 size;
    float2 uv;
    float2 uvSize;
};

struct RowInfo {
    float y;
    float prevY;
    uint  block;
    uint  packed;
};

StructuredBuffer<CellInstance> cells  : register(t0);
StructuredBuffer<GlyphEntry>   glyphs : register(t1);
StructuredBuffer<RowInfo>      rows   : register(t2);
StructuredBuffer<uint>         ulCols : register(t3);

Texture2D<float>  atlas       : register(t4);
Texture2D<float4> colour      : register(t5);
SamplerState      linearClamp : register(s0);

struct BackgroundOut {
    float4 position : SV_Position;
    float2 uv       : TEXCOORD0;
    float4 color    : COLOR0;
};

struct RuleOut {
    float4 position  : SV_Position;
    float2 uv        : TEXCOORD0;
    float4 color     : COLOR0;
    nointerpolation uint  style     : TEXCOORD1;
    float                 thickness : TEXCOORD2;
};

struct CellOut {
    float4 position : SV_Position;
    float2 uv       : TEXCOORD0;
    nointerpolation float colour : TEXCOORD1;
    float4 color    : COLOR0;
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

float penX(uint col) {
    float x = padX + float(col) * cellW;
    return floor(round(x * 3.0f) / 3.0f);
}

float2 settlePen(RowInfo ri, uint prevCol, uint col) {
    float toX = padX + float(col) * cellW;
    float fromX = (prevCol >= COMMAND_STATUS_TEXT)
        ? toX
        : padX + float(prevCol) * cellW;
    float x = lerp(fromX, toX, reflowP);
    return float2(floor(round(x * 3.0f) / 3.0f), lerp(ri.prevY, ri.y, reflowP));
}

float4 offscreen() {
    return float4(0.0f, 0.0f, 2.0f, 1.0f);
}

float ageSeconds(uint birthMs) {
    return float(timeMs - birthMs) * 0.001f;
}

float smoother(float t) {
    t = saturate(t);
    return t * t * t * (t * (t * 6.0f - 15.0f) + 10.0f);
}

struct Entrance {
    float  alpha;
    float2 offset;
    float2 scale;
    float2 anchor;
    float  warm;
};

Entrance entranceIdentity() {
    Entrance e;
    e.alpha = 1.0f;
    e.offset = float2(0.0f, 0.0f);
    e.scale = float2(1.0f, 1.0f);
    e.anchor = float2(0.5f, 0.5f);
    e.warm = 0.0f;
    return e;
}

float4 toClip(float2 p) {
    return float4(p.x / viewport.x * 2.0f - 1.0f,
                  1.0f - p.y / viewport.y * 2.0f,
                  0.0f, 1.0f);
}

float semanticDepth(RowInfo row) {
    if ((flagsMask & FX_DEPTH) == 0u
        || row.block == 0u
        || semanticBlock <= row.block
        || (row.packed & RF_FOCUSED) != 0u) {
        return 0.0f;
    }
    return min(5.0f, float(semanticBlock - row.block));
}

uint semanticForeground(RowInfo row, uint col, uint fallback) {
    if ((row.packed & RF_PROMPT) == 0u || col != (row.packed >> ROW_META_SHIFT)) {
        return fallback;
    }
    if ((row.packed & RF_FAILED) != 0u) {
        return themeError;
    }
    if ((row.packed & RF_COMPLETE) != 0u) {
        return themeSuccess;
    }
    return themeAccent;
}

// --------------------------------------------------------------- command gutter

BackgroundOut block_gutter_vertex(uint vid : SV_VertexID, uint iid : SV_InstanceID) {
    RowInfo row = rows[iid];
    BackgroundOut outVert;
    uint flags = row.packed & 0xFFu;
    float rowAlpha = float((row.packed >> 8u) & 0xFFu) / 255.0f;
    if (row.block == 0u || (flagsMask & FX_BLOCKS) == 0u) {
        outVert.position = offscreen();
        outVert.uv = float2(0.0f, 0.0f);
        outVert.color = float4(0.0f, 0.0f, 0.0f, 0.0f);
        return outVert;
    }

    uint packed = gutterRunning;
    float alpha = 0.72f;
    if ((flags & RF_FAILED) != 0u) {
        packed = gutterError;
        alpha = 1.0f;
    } else if ((flags & RF_RUNNING) != 0u) {
        float pulse = 0.5f + 0.5f * sin(float(timeMs) * 0.0065f);
        alpha = lerp(0.58f, 1.0f, pulse);
    } else if ((flags & RF_COMPLETE) != 0u) {
        packed = gutterSuccess;
        alpha = 1.0f;
    }

    float width = gutterWidth;
    if ((flags & RF_FOCUSED) != 0u) {
        width += gutterWidth;
        alpha = 1.0f;
    } else if ((flags & RF_DIMMED) != 0u) {
        alpha *= 0.34f;
    }
    if (row.block == semanticBlock) {
        float eventAge = float(timeMs - semanticEventMs) * 0.001f;
        if (semanticPhase == 3u && eventAge < 0.42f) {
            float launch = smoother(1.0f - eventAge / 0.42f);
            width += gutterWidth * launch;
            alpha = max(alpha, 0.72f + 0.28f * launch);
        } else if (semanticPhase == 4u && eventAge < 0.48f) {
            float completion = sin(saturate(eventAge / 0.48f) * MT_M_PI_F);
            width += gutterWidth * 0.8f * completion;
            alpha = max(alpha, 0.72f + 0.28f * completion);
        }
    }
    float2 corner = float2(float(vid & 1u), float((vid >> 1u) & 1u));
    float2 p = float2(gutterX, row.y) + corner * float2(width, cellH + 0.5f);
    outVert.position = toClip(p);
    outVert.uv = float2(0.0f, 0.0f);
    float4 colVal = unpackSrgb(packed);
    outVert.color = float4(colVal.rgb, colVal.a * alpha * rowAlpha);
    return outVert;
}

float4 block_gutter_fragment(BackgroundOut input) : SV_Target {
    return float4(input.color.rgb * input.color.a, input.color.a);
}

// ---------------------------------------------------------------- backgrounds

BackgroundOut cell_bg_vertex(uint vid : SV_VertexID, uint iid : SV_InstanceID) {
    CellInstance ci = cells[iid];
    BackgroundOut outVert;
    uint col = iid % cols;
    uint row = iid / cols;
    RowInfo ri = rows[row];
    if ((ci.bg & 0xFFu) == 0u) {
        outVert.position = offscreen();
        outVert.uv = float2(0.0f, 0.0f);
        outVert.color = float4(0.0f, 0.0f, 0.0f, 0.0f);
        return outVert;
    }

    uint ciPrevCol = (ci.flagsPrevCol >> 16u) & 0xFFFFu;
    float rowAlpha = float((ri.packed >> 8u) & 0xFFu) / 255.0f;
    float2 corner = float2(float(vid & 1u), float((vid >> 1u) & 1u));
    float toX0 = padX + float(col) * cellW;
    float fromX0 = (ciPrevCol == 0xFFFFu) ? toX0 : (padX + float(ciPrevCol) * cellW);
    float x0 = lerp(fromX0, toX0, reflowP);
    float y0 = lerp(ri.prevY, ri.y, reflowP);
    float quadW = cellW + bleedRight * float((col + 1u == cols) ? 1u : 0u);
    float2 p = float2(x0, y0) + corner * float2(quadW, cellH);

    outVert.position = toClip(p);
    outVert.uv = float2(0.0f, 0.0f);

    float4 bg = unpackSrgb(ci.bg);
    outVert.color = float4(bg.rgb, bg.a * rowAlpha);
    return outVert;
}

float4 cell_bg_fragment(BackgroundOut input) : SV_Target {
    return float4(input.color.rgb * input.color.a, input.color.a);
}

// ------------------------------------------------------- underline / strike rules

RuleOut cell_rule_vertex(uint vid : SV_VertexID, uint iid : SV_InstanceID) {
    uint ruleId = iid + baseInstance;
    uint cell = ruleId / 3u;
    uint which = ruleId % 3u;
    CellInstance ci = cells[cell];
    uint ciFlags = ci.flagsPrevCol & 0xFFFFu;
    uint ciPrevCol = (ci.flagsPrevCol >> 16u) & 0xFFFFu;

    RuleOut outVert;
    outVert.uv = float2(0.0f, 0.0f);
    outVert.color = float4(0.0f, 0.0f, 0.0f, 0.0f);
    outVert.style = UL_SINGLE;
    outVert.thickness = ruleThickness;

    uint want = (which == 0u) ? CF_UNDERLINE
              : (which == 1u) ? CF_STRIKE
                              : CF_OVERLINE;
    if ((ciFlags & want) == 0u) {
        outVert.position = offscreen();
        return outVert;
    }

    uint col = cell % cols;
    uint row = cell / cols;
    RowInfo ri = rows[row];
    float rowAlpha = float((ri.packed >> 8u) & 0xFFu) / 255.0f;
    if (rowAlpha <= 0.0f) {
        outVert.position = offscreen();
        return outVert;
    }
    uint style = (which == 0u) ? ((ciFlags & CF_ULSTYLE) >> 11u) : 0u;
    bool tall = (which == 0u) && (style == UL_DOUBLE || style == UL_CURLY);
    float height = ruleThickness * (tall ? UL_BAND : 1.0f);

    float toX0 = padX + float(col) * cellW;
    float fromX0 = (ciPrevCol == 0xFFFFu) ? toX0 : (padX + float(ciPrevCol) * cellW);
    float x0 = lerp(fromX0, toX0, reflowP);
    float rowY = lerp(ri.prevY, ri.y, reflowP);
    float clampedUnderlineY = clamp(underlineY, 0.0f, max(cellH - height, 0.0f));
    float y0 = (which == 1u) ? (rowY + strikeY)
             : (which == 2u) ? (rowY + ruleThickness)
                             : (rowY + clampedUnderlineY);

    float2 corner = float2(float(vid & 1u), float((vid >> 1u) & 1u));
    float2 p = float2(x0, y0) + corner * float2(cellW, height);
    outVert.position = toClip(p);
    outVert.uv = float2(x0 + corner.x * cellW, corner.y);
    outVert.style = (style == 0u) ? UL_SINGLE : style;
    outVert.thickness = ruleThickness;

    float4 fg = unpackSrgb(semanticForeground(ri, col, ci.fg));
    if (which == 0u && ulColours != 0u) {
        uint ul = ulCols[cell];
        if (ul != 0u) {
            fg.rgb = unpackSrgb(ul).rgb;
        }
    }
    if ((ciFlags & CF_DIM) != 0u) {
        fg.a *= DIM_ALPHA;
    }
    if ((ciFlags & CF_BLINK) != 0u) {
        fg.a *= blinkAlpha;
    }
    outVert.color = float4(fg.rgb, fg.a * rowAlpha);
    return outVert;
}

float4 cell_rule_fragment(RuleOut input) : SV_Target {
    float band = input.thickness * UL_BAND;
    float cov = 1.0f;

    if (input.style == UL_DOUBLE) {
        float third = 1.0f / 3.0f;
        cov = (input.uv.y < third || input.uv.y > 1.0f - third) ? 1.0f : 0.0f;
    } else if (input.style == UL_CURLY) {
        float period = max(input.thickness * 6.0f, 4.0f);
        float amplitude = (band - input.thickness) * 0.5f;
        float centre = band * 0.5f;
        float wave = centre + sin(input.uv.x / period * 6.2831853f) * amplitude;
        float dist = abs(input.uv.y * band - wave);
        float fw = fwidth(dist);
        cov = 1.0f - smoothstep(input.thickness * 0.5f - fw,
                                input.thickness * 0.5f + fw,
                                dist);
    } else if (input.style == UL_DOTTED) {
        float period = max(input.thickness * 2.0f, 2.0f);
        cov = (frac(input.uv.x / period) < 0.5f) ? 1.0f : 0.0f;
    } else if (input.style == UL_DASHED) {
        float period = max(input.thickness * 6.0f, 6.0f);
        cov = (frac(input.uv.x / period) < 0.6f) ? 1.0f : 0.0f;
    }

    float a = input.color.a * cov;
    return float4(input.color.rgb * a, a);
}

// --------------------------------------------------------------------- glyphs

CellOut cell_vertex(uint vid : SV_VertexID, uint iid : SV_InstanceID) {
    uint cellIndex = iid;

    CellInstance ci = cells[cellIndex];
    GlyphEntry g = glyphs[ci.glyph & 0x00FFFFFFu];
    float isColour = ((ci.glyph & 0x01000000u) != 0u) ? 1.0f : 0.0f;
    CellOut outVert;

    if (g.size.x <= 0.0f) {
        outVert.position = offscreen();
        outVert.uv = float2(0.0f, 0.0f);
        outVert.colour = 0.0f;
        outVert.color = float4(0.0f, 0.0f, 0.0f, 0.0f);
        return outVert;
    }

    uint ciFlags = ci.flagsPrevCol & 0xFFFFu;
    uint ciPrevCol = (ci.flagsPrevCol >> 16u) & 0xFFFFu;

    uint col = cellIndex % cols;
    uint row = cellIndex / cols;
    RowInfo ri = rows[row];
    float rowAlpha = float((ri.packed >> 8u) & 0xFFu) / 255.0f;

    float age = ageSeconds(ci.birthMs);
    float2 quadOffset = g.offset;
    float2 quadSize   = g.size;
    float  alpha = 1.0f;
    float  s = max(durationScale, 0.0f);

    bool typed = (row == typedRow)
        && (col >= typedColFrom) && (col <= typedColTo)
        && ((timeMs - ci.birthMs) <= (timeMs - typedMs));

    Entrance e = entranceIdentity();

    if (typed && s > 0.0f) {
        KeypressEntrance k = keypressEntrance(keypressVariant, age, s, cellW, cellH);
        e.alpha = k.alpha;
        e.offset = k.offset;
        e.scale = k.scale;
        e.anchor = k.anchor;
        e.warm = k.warm;
    }
    alpha = e.alpha;

    bool commandStatus = (ciPrevCol == COMMAND_STATUS_PULSE)
        || (ciPrevCol == COMMAND_STATUS_TEXT);
    if (commandStatus && s > 0.0f) {
        float statusAge = ageSeconds(commandStatusEntranceStartedMs);
        float statusP = smoother(statusAge / (COMMAND_STATUS_ENTRANCE_SECONDS * s));
        alpha *= statusP;
    }

    if (alpha <= 0.0f) {
        outVert.position = offscreen();
        outVert.uv = float2(0.0f, 0.0f);
        outVert.colour = 0.0f;
        outVert.color = float4(0.0f, 0.0f, 0.0f, 0.0f);
        return outVert;
    }

    float2 corner = float2(float(vid & 1u), float((vid >> 1u) & 1u));
    float2 settled = settlePen(ri, ciPrevCol, col);
    float2 pen = float2(settled.x, settled.y + baseline);
    float2 pivot = quadOffset + quadSize * e.anchor;
    float2 scaled = pivot + (quadOffset - pivot) * e.scale;
    float2 p = pen + scaled + corner * quadSize * e.scale;
    p += e.offset;

    outVert.position = toClip(p);
    outVert.uv = g.uv + corner * g.uvSize;

    float4 fg = unpackSrgb(semanticForeground(ri, col, ci.fg));
    if ((ciFlags & CF_DIM) != 0u) {
        fg.a *= DIM_ALPHA;
    }
    if ((ciFlags & CF_BLINK) != 0u) {
        fg.a *= blinkAlpha;
    }
    if (ciPrevCol == COMMAND_STATUS_PULSE && commandStatusPulse != 0u) {
        uint pulseMs = (timeMs - commandStatusPulseStartedMs) % 1600u;
        float phase = float(pulseMs) * (2.0f * MT_M_PI_F / 1600.0f);
        float breath = 0.5f + 0.5f * cos(phase);
        fg.a *= lerp(0.42f, 1.0f, breath);
    }
    if (e.warm > 0.0f) {
        fg.rgb = lerp(fg.rgb, srgbToLinear(KP_HEAT_COLOR), e.warm);
    }
    float depth = semanticDepth(ri);
    if (depth > 0.0f) {
        alpha *= max(0.58f, 1.0f - depth * 0.14f);
    }
    if ((ri.packed & RF_DIMMED) != 0u) {
        alpha *= 0.34f;
    }
    alpha *= rowAlpha;
    outVert.colour = isColour;
    outVert.color = float4(fg.rgb, fg.a * alpha);
    return outVert;
}

float4 cell_fragment(CellOut input) : SV_Target {
    if (input.colour > 0.5f) {
        return colour.SampleLevel(linearClamp, input.uv, 0.0f) * input.color.a;
    }

    float raw = atlas.SampleLevel(linearClamp, input.uv, 0.0f);
    float cov = (raw > 0.0f) ? pow(raw, gammaBoost) : 0.0f;
    float a = cov * input.color.a;
    return float4(input.color.rgb * a, a);
}
