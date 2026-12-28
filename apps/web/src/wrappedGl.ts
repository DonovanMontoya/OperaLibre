// The year-in-review backdrop: one WebGL2 canvas shared by every slide.
//
// A single full-screen fragment shader holds every scene. Moving between
// slides draws the outgoing and incoming scene together and dissolves one into
// the other along a noise front. A second program draws a few thousand points
// whose positions are computed entirely on the GPU from their index and the
// clock, so the CPU uploads nothing per frame but a handful of uniforms.

import { loadImage } from "./coverPicture";
import { PALETTES, SCENES, type PaletteName, type SceneName } from "./wrappedModel";

const VERTEX = `#version 300 es
in vec2 aPos;
void main() { gl_Position = vec4(aPos, 0.0, 1.0); }
`;

const FRAGMENT = `#version 300 es
precision highp float;
uniform vec2 uRes;
uniform float uTime;
uniform float uMix;
uniform float uPulse;
uniform float uBeat;
uniform vec2 uPointer;
uniform int uSceneA;
uniform int uSceneB;
uniform vec3 uPalA[3];
uniform vec3 uPalB[3];
uniform sampler2D uCoverA;
uniform sampler2D uCoverB;
uniform float uHasCoverA;
uniform float uHasCoverB;
out vec4 outColor;

const float TAU = 6.28318530718;

// smoothstep with its edges in either order. GLSL leaves edge0 >= edge1
// undefined, and a falling edge is what most of these scenes want.
float ss(float a, float b, float x) {
  return a < b ? smoothstep(a, b, x) : 1.0 - smoothstep(b, a, x);
}

float hash(vec2 p) {
  p = fract(p * vec2(123.34, 456.21));
  p += dot(p, p + 45.32);
  return fract(p.x * p.y);
}
vec2 hash2(vec2 p) {
  return fract(sin(vec2(dot(p, vec2(127.1, 311.7)), dot(p, vec2(269.5, 183.3)))) * 43758.5453);
}
float noise(vec2 p) {
  vec2 i = floor(p);
  vec2 f = fract(p);
  vec2 u = f * f * (3.0 - 2.0 * f);
  return mix(mix(hash(i), hash(i + vec2(1, 0)), u.x), mix(hash(i + vec2(0, 1)), hash(i + vec2(1, 1)), u.x), u.y);
}
float fbm(vec2 p) {
  float value = 0.0;
  float amp = 0.5;
  mat2 turn = mat2(1.6, 1.2, -1.2, 1.6);
  for (int i = 0; i < 5; i++) {
    value += amp * noise(p);
    p = turn * p;
    amp *= 0.5;
  }
  return value;
}

// Noise around the centre, for a pattern drawn by angle. The angle jumps by a
// whole turn where atan wraps, left of centre, and noise read straight from it
// tears there into a faint line. Two readings a turn apart, blended, agree at
// the wrap. turns is the angle in turns; perTurn sets the detail.
float fbmAround(float turns, float perTurn, float y) {
  float u = fract(turns);
  return mix(fbm(vec2(u * perTurn, y)), fbm(vec2((u - 1.0) * perTurn, y)), u);
}
vec3 ramp(vec3 c0, vec3 c1, vec3 c2, float t) {
  t = clamp(t, 0.0, 1.0);
  return t < 0.5 ? mix(c0, c1, t * 2.0) : mix(c1, c2, t * 2.0 - 1.0);
}

// 0: domain-warped ink, the fbm fed back into itself twice.
vec3 nebula(vec2 p, float t, vec3 c0, vec3 c1, vec3 c2) {
  p += uPointer * 0.08;
  vec2 q = vec2(fbm(p * 1.4 + t * 0.05), fbm(p * 1.4 + vec2(5.2, 1.3) - t * 0.04));
  vec2 r = vec2(fbm(p * 1.4 + 3.2 * q + vec2(1.7, 9.2) + t * 0.11), fbm(p * 1.4 + 3.2 * q + vec2(8.3, 2.8) + t * 0.09));
  float f = fbm(p * 1.4 + 3.5 * r);
  vec3 col = ramp(c0, c1, c2, f * f * 1.7 + 0.15 * length(q));
  col += c2 * pow(clamp(length(r) - 0.55, 0.0, 1.0), 2.0) * 1.4;
  // Stars: a lit point somewhere inside one grid cell in thirty.
  vec2 grid = p * 36.0;
  vec2 cell = floor(grid);
  vec2 offset = (hash2(cell) - 0.5) * 0.6;
  float point = ss(0.09, 0.0, length(fract(grid) - 0.5 - offset));
  float star = step(0.967, hash(cell)) * point * (0.5 + 0.5 * sin(t * 3.0 + hash(cell + 7.0) * TAU));
  return col + star * c2 * 0.8 * (1.0 - f);
}

// 1: a tunnel of rings rushing toward the viewer.
vec3 tunnel(vec2 p, float t, vec3 c0, vec3 c1, vec3 c2) {
  p += uPointer * 0.05;
  float r = max(length(p), 1e-3);
  float a = atan(p.y, p.x);
  float z = 0.32 / r + t * 0.85;
  float rings = 0.5 + 0.5 * sin(z * 9.0 - uPulse * 6.0);
  float spokes = 0.5 + 0.5 * sin(a * 7.0 + z * 1.7 + sin(z) * 1.5);
  float grain = fbmAround(a / TAU, 3.0 * TAU, z * 1.5);
  float depth = ss(0.0, 0.6, r);
  vec3 col = ramp(c0, c1, c2, rings * 0.55 + spokes * grain * 0.6) * depth;
  col += c2 * 0.05 / (r + 0.03);
  col += c2 * pow(rings, 24.0) * depth * 0.6;
  return col;
}

// 2: the year's cover, folded into an eight-way kaleidoscope and stirred.
vec3 cover(vec2 p, float t, vec3 c0, vec3 c1, vec3 c2, sampler2D tex, float hasCover) {
  if (hasCover < 0.5) return nebula(p, t, c0, c1, c2);
  float r = length(p);
  float a = atan(p.y, p.x) + t * 0.05;
  float seg = TAU / 8.0;
  a = abs(mod(a, seg) - seg * 0.5);
  vec2 k = vec2(cos(a), sin(a)) * r;
  vec2 warp = 0.09 * vec2(fbm(k * 3.0 + t * 0.25), fbm(k * 3.0 - t * 0.2 + 4.0));
  vec2 uv = k * 0.75 + warp + vec2(0.5) + vec2(t * 0.015, 0.0);
  float split = 0.006 + 0.012 * uPulse;
  vec3 img = vec3(texture(tex, uv + vec2(split, 0.0)).r, texture(tex, uv).g, texture(tex, uv - vec2(split, 0.0)).b);
  float luma = dot(img, vec3(0.299, 0.587, 0.114));
  vec3 col = mix(img, ramp(c0, c1, c2, luma), 0.3);
  // Keep the light ink readable over light covers: the brightest areas are
  // pulled down to a mid-dark level like every other scene and toward the
  // palette, so a white cover turns into a warm shade instead of flat grey.
  float lit = dot(col, vec3(0.299, 0.587, 0.114));
  col *= min(1.0, 0.32 / max(lit, 0.001));
  col = mix(col, (c0 + c1) * 0.5, 0.45 * ss(0.32, 0.85, lit));
  col *= 0.55 + 0.45 * ss(1.2, 0.2, r);
  return col;
}

float blobField(vec2 p, float t) {
  float field = 0.0;
  for (int i = 0; i < 7; i++) {
    float fi = float(i);
    vec2 c = 0.6 * vec2(sin(t * 0.37 * (1.0 + fi * 0.13) + fi * 1.7), cos(t * 0.29 * (1.0 + fi * 0.17) + fi * 2.3));
    c.x *= uRes.x / uRes.y;
    float radius = 0.16 + 0.05 * sin(fi * 3.1 + t * 0.5);
    vec2 d = p - c;
    field += radius * radius / max(dot(d, d), 1e-4);
  }
  return field;
}

// 3: metaballs with a glossy rim, lit from the gradient of their own field.
vec3 blobs(vec2 p, float t, vec3 c0, vec3 c1, vec3 c2) {
  p += uPointer * 0.06;
  float f = blobField(p, t);
  float e = 0.004;
  vec2 grad = vec2(blobField(p + vec2(e, 0.0), t) - f, blobField(p + vec2(0.0, e), t) - f) / e;
  vec3 n = normalize(vec3(-grad * 0.02, 1.0));
  float light = clamp(dot(n, normalize(vec3(-0.4, 0.6, 0.7))), 0.0, 1.0);
  float inside = ss(0.95, 1.05, f);
  vec3 bg = ramp(c0, c1, c2, fbm(p * 2.0 + t * 0.05) * 0.5) * 0.6;
  vec3 body = ramp(c0, c1, c2, 0.35 + 0.45 * light + 0.15 * sin(f * 2.0 + t));
  float spec = pow(clamp(dot(reflect(vec3(0, 0, -1), n), normalize(vec3(-0.3, 0.5, 0.8))), 0.0, 1.0), 24.0);
  float rim = ss(0.75, 1.0, f) - ss(1.0, 1.4, f);
  return mix(bg, body + spec * 0.8, inside) + rim * c2 * 0.7;
}

// 4: a sunburst, twenty-four beams for twenty-four hours.
vec3 rays(vec2 p, float t, vec3 c0, vec3 c1, vec3 c2) {
  p += uPointer * 0.05;
  float r = length(p);
  float a = atan(p.y, p.x) / TAU + 0.5 + t * 0.01;
  float beams = pow(abs(sin(a * 3.14159265 * 24.0)), 10.0);
  float burst = fbmAround(a, 24.0, r * 3.0 - t * 0.7);
  vec3 col = ramp(c0, c1, c2, burst * 0.7 + 0.15) * (0.35 + 0.9 * beams * ss(1.4, 0.05, r));
  col += c2 * 0.08 / (r + 0.05);
  float ring = ss(0.012, 0.0, abs(r - 0.42 - 0.01 * sin(a * TAU * 8.0 + t)));
  return col + ring * c2 * 0.6;
}

// 5: a horizon: a striped sun over a grid scrolling toward the viewer.
vec3 horizon(vec2 p, float t, vec3 c0, vec3 c1, vec3 c2) {
  p.x += uPointer.x * 0.04;
  float h = -0.08;
  if (p.y < h) {
    float depth = 0.35 / (h - p.y + 0.02);
    vec2 g = vec2(p.x * depth, depth + t * 1.4);
    vec2 lines = abs(fract(g) - 0.5) / fwidth(g);
    float grid = 1.0 - clamp(min(lines.x, lines.y), 0.0, 1.0);
    float fade = exp(-depth * 0.09);
    vec3 floorCol = mix(c0, c1 * 0.25, fade);
    return floorCol + grid * fade * mix(c1, c2, fade);
  }
  vec3 sky = mix(ramp(c0, c1, c2, 0.55), c0, ss(h, 0.9, p.y));
  vec2 sunPos = vec2(0.0, 0.16);
  float d = length(p - sunPos);
  float sun = ss(0.30, 0.295, d);
  float slats = step(0.5, fract((p.y - sunPos.y) * 22.0 - t * 0.6)) + step(sunPos.y - 0.02, p.y);
  sun *= clamp(slats, 0.0, 1.0);
  vec3 sunCol = mix(c1, c2, ss(sunPos.y - 0.3, sunPos.y + 0.3, p.y));
  float ridge = h + 0.06 + 0.14 * fbm(vec2(p.x * 2.2 + 3.0, 1.0)) * ss(0.1, 0.9, abs(p.x));
  vec3 col = sky + c2 * 0.25 * exp(-d * 4.0);
  col = mix(col, sunCol, sun);
  return mix(col, c0 * 0.6, step(p.y, ridge));
}

// 6: drifting Voronoi cells with lit edges.
vec3 cells(vec2 p, float t, vec3 c0, vec3 c1, vec3 c2) {
  p += uPointer * 0.06;
  vec2 g = p * 3.2;
  vec2 cell = floor(g);
  vec2 f = fract(g);
  float best = 8.0;
  float second = 8.0;
  vec2 id = vec2(0.0);
  for (int y = -1; y <= 1; y++) {
    for (int x = -1; x <= 1; x++) {
      vec2 o = vec2(x, y);
      vec2 h = hash2(cell + o);
      vec2 point = o + 0.5 + 0.42 * sin(t * 0.6 + TAU * h);
      float d = length(point - f);
      if (d < best) { second = best; best = d; id = cell + o; }
      else if (d < second) { second = d; }
    }
  }
  float edge = ss(0.06, 0.0, second - best);
  float shade = hash(id);
  vec3 col = ramp(c0, c1, c2, 0.15 + shade * 0.6) * (0.55 + 0.45 * (1.0 - best));
  return col + edge * c2 * (0.6 + 0.4 * sin(t * 2.0 + shade * TAU));
}

// The genre scenes. Each dresses the genres slide for one kind of book.

// 7, science fiction: stars stretched into streaks, rushing out of the centre.
vec3 warp(vec2 p, float t, vec3 c0, vec3 c1, vec3 c2) {
  p += uPointer * 0.05;
  float r = max(length(p), 1e-3);
  float a = atan(p.y, p.x) / TAU + 0.5;
  vec3 col = mix(c1 * 0.3, c0, ss(0.0, 1.1, r));
  col += c1 * 0.22 * fbmAround(a, 9.0, r * 2.0 - t * 0.4) * ss(0.05, 0.9, r);
  for (int layer = 0; layer < 3; layer++) {
    float fl = float(layer);
    float lanes = 80.0 + fl * 70.0;
    float lane = floor(a * lanes);
    float h = hash(vec2(lane, fl * 7.0 + 1.0));
    float head = fract(h * 13.0 + t * (0.25 + 0.35 * h + fl * 0.1));
    float reach = head * head * 1.7;
    float tail = 0.03 + 0.3 * head;
    float along = ss(reach - tail, reach, r) * step(r, reach);
    float across = ss(0.22, 0.0, abs(fract(a * lanes) - 0.5));
    col += mix(c2, vec3(1.0), head * 0.6) * along * across * step(0.45, h) * (0.5 + head);
  }
  col += c2 * 0.035 / (r + 0.02);
  // A dashed ring, like a readout around a viewfinder.
  float ring = ss(0.005, 0.0, abs(r - 0.36)) * step(0.5, fract(a * 48.0 + t * 0.15));
  return col + ring * c2 * 0.45;
}

// 8, fantasy: aurora curtains over dark mountains, under a sky of stars.
vec3 aurora(vec2 p, float t, vec3 c0, vec3 c1, vec3 c2) {
  p += uPointer * 0.04;
  vec3 col = mix(c0 * 1.8 + c1 * 0.05, c0 * 0.6, ss(-0.5, 0.9, p.y));
  vec2 grid = p * 42.0;
  vec2 cell = floor(grid);
  float point = ss(0.08, 0.0, length(fract(grid) - 0.5 - (hash2(cell) - 0.5) * 0.6));
  col += step(0.965, hash(cell)) * point * c2 * (0.4 + 0.4 * sin(t * 2.0 + hash(cell + 3.0) * TAU));
  for (int i = 0; i < 3; i++) {
    float fi = float(i);
    float x = p.x * (1.1 + fi * 0.35) + t * (0.04 + fi * 0.025) + fi * 3.0;
    float base = -0.02 + fi * 0.1 + 0.3 * (fbm(vec2(x * 0.7, fi + t * 0.06)) - 0.5);
    float height = 0.35 + 0.3 * fbm(vec2(x * 1.6, 4.0 + fi));
    float above = p.y - base;
    float curtain = ss(0.0, 0.025, above) * ss(height, 0.0, above);
    curtain *= 0.55 + 0.45 * sin(x * 34.0 + fbm(vec2(x * 5.0, t * 0.25)) * 7.0);
    vec3 tint = mix(c1, c2, clamp(above / height + fi * 0.15, 0.0, 1.0));
    col += tint * curtain * (0.6 - fi * 0.14) * exp(-max(above, 0.0) * 1.4);
  }
  float far = -0.3 + 0.2 * fbm(vec2(p.x * 1.5 + 7.0, 2.0)) + 0.07 * abs(sin(p.x * 2.6 + 1.0));
  float near = -0.46 + 0.16 * fbm(vec2(p.x * 2.8 + 2.0, 5.0));
  col = mix(col, c0 * 0.9 + c1 * 0.06, step(p.y, far));
  return mix(col, c0 * 0.35, step(p.y, near));
}

// 9, horror: a pale moon through rolling fog over bare trees. The red
// swell is the soundtrack's heartbeat; now and then, lightning.
vec3 fog(vec2 p, float t, vec3 c0, vec3 c1, vec3 c2) {
  p += uPointer * 0.03;
  vec2 moon = vec2(0.2, 0.28);
  float d = length(p - moon);
  vec3 col = c0 + c1 * 0.1 * ss(0.9, -0.5, p.y);
  col += c2 * 0.8 * ss(0.13, 0.125, d) * (0.7 + 0.3 * fbm(p * 10.0));
  col += c2 * 0.16 * exp(-d * 5.0);
  float spikes = pow(abs(sin(p.x * 7.0 + fbm(vec2(p.x * 3.0, 0.5)) * 4.0)), 24.0) * 0.5;
  float trees = -0.4 + spikes * (0.6 + 0.4 * fbm(vec2(p.x * 9.0, 2.0))) + 0.06 * fbm(vec2(p.x * 12.0, 1.0));
  col = mix(col, c0 * 0.4, ss(0.006, -0.006, p.y - trees));
  for (int i = 0; i < 2; i++) {
    float fi = float(i);
    float f = fbm(vec2(p.x * 1.4 + t * (0.05 + fi * 0.05) + fi * 4.0, p.y * 2.6 - fi + t * 0.02));
    float amount = ss(0.3, -0.7, p.y) * f * (0.8 - fi * 0.25);
    col = mix(col, mix(c1 * 0.35, c2 * 0.45, f), clamp(amount, 0.0, 1.0));
  }
  col += c1 * uBeat * 0.45 * ss(0.3, 1.2, length(p));
  float flash = step(0.988, hash(vec2(floor(t * 7.0), 3.0)));
  col += c2 * 0.22 * flash;
  return col * ss(1.3, 0.25, length(p));
}

float dot2(vec2 v) { return dot(v, v); }
// A heart about one unit tall, its point at the origin.
float sdHeart(vec2 p) {
  p.x = abs(p.x);
  if (p.y + p.x > 1.0) return sqrt(dot2(p - vec2(0.25, 0.75))) - sqrt(2.0) / 4.0;
  return sqrt(min(dot2(p - vec2(0.0, 1.0)), dot2(p - 0.5 * max(p.x + p.y, 0.0)))) * sign(p.x - p.y);
}

// 10, romance: soft light and drifting hearts, out of focus.
vec3 hearts(vec2 p, float t, vec3 c0, vec3 c1, vec3 c2) {
  p += uPointer * 0.05;
  vec3 col = mix(c0, c1 * 0.4, ss(-1.0, 0.9, p.y + 0.3 * fbm(p * 1.5 + t * 0.05)));
  col += c2 * 0.14 * ss(1.0, 0.0, length(p - vec2(-0.45, 0.5)));
  for (int layer = 0; layer < 3; layer++) {
    float fl = float(layer);
    float scale = 2.6 + fl * 2.2;
    vec2 q = p * scale;
    q.y -= t * (0.18 + fl * 0.1);
    q.x += sin(q.y * 0.8 + fl * 2.0 + t * 0.3) * 0.25;
    vec2 cell = floor(q);
    vec2 local = fract(q) - 0.5 - (hash2(cell + fl) - 0.5) * 0.35;
    float h = hash(cell + fl * 11.0);
    float size = 0.16 + 0.12 * hash(cell + 5.0);
    float heart = sdHeart(vec2(local.x, local.y + size * 0.55) / size) * size;
    float disc = length(local) - size * 0.55;
    float shape = mix(disc, heart, step(0.45, hash(cell + 9.0)));
    float blur = 0.012 + (2.0 - fl) * 0.03;
    float lit = ss(blur, -blur, shape) * step(0.5, h);
    vec3 tint = mix(c1, c2, hash(cell + 2.0));
    col += tint * lit * (0.3 + 0.2 * sin(t * 1.4 + h * TAU)) * (1.0 - fl * 0.25);
  }
  return col;
}

// 11, mystery: night rain, and a street lamp cut into stripes by blinds.
vec3 rain(vec2 p, float t, vec3 c0, vec3 c1, vec3 c2) {
  p += uPointer * 0.03;
  vec3 col = mix(c0, c1 * 0.45, ss(-0.9, 0.9, p.y));
  vec2 lamp = vec2(0.5, 0.62);
  vec2 v = p - lamp;
  float cone = ss(0.5, 0.0, abs(atan(v.x, -v.y) + 0.45)) * ss(1.8, 0.0, length(v));
  float blinds = ss(0.3, 0.55, fract((p.y + p.x * 0.3) * 8.0 + 0.1 * sin(t * 0.3)));
  col += c2 * cone * blinds * 0.32;
  col += c2 * 0.6 * exp(-length(v) * 10.0);
  for (int i = 0; i < 3; i++) {
    float fi = float(i);
    vec2 q = vec2((p.x + p.y * 0.18) * (26.0 + fi * 16.0), p.y * (1.4 + fi * 0.5) + t * (2.4 + fi * 1.2));
    float column = floor(q.x);
    float h = hash(vec2(column, fi * 17.0));
    float y = fract(q.y + h * 10.0);
    float streak = ss(0.0, 0.04, y) * ss(0.3, 0.04, y);
    float line = ss(0.14, 0.0, abs(fract(q.x) - 0.5));
    col += mix(c1 * 0.9, c2, cone * 0.8) * streak * line * step(0.5, h) * (0.1 + fi * 0.05);
  }
  float wet = ss(-0.55, -0.85, p.y) * (0.5 + 0.5 * sin(p.x * 40.0 + t * 3.0 + fbm(p * 8.0) * 5.0));
  return col + c2 * wet * 0.05;
}

// 12, history: an old map. Coastlines and contour lines on aged paper, a
// grid of meridians, and a dotted route inching across it.
vec3 oldMap(vec2 p, float t, vec3 c0, vec3 c1, vec3 c2) {
  p += uPointer * 0.04;
  vec2 m = p + vec2(t * 0.015, 0.0);
  float land = fbm(m * 1.7 + 3.0);
  float grain = fbm(p * 5.0) * 0.6 + fbm(p * 28.0) * 0.25;
  vec3 paper = mix(c0 * 1.6, c1 * 0.62, grain);
  float isLand = ss(0.47, 0.49, land);
  vec3 col = mix(paper * 0.7, paper, isLand);
  float k = land * 14.0;
  float contour = 1.0 - clamp(abs(fract(k - 0.5) - 0.5) / max(fwidth(k), 1e-4), 0.0, 1.0);
  col = mix(col, c2 * 0.75, contour * 0.28 * isLand);
  float coastK = (land - 0.48) / max(fwidth(land), 1e-5);
  col = mix(col, c2 * 0.9, (1.0 - clamp(abs(coastK) / 1.6, 0.0, 1.0)) * 0.8);
  float hatch = step(0.5, fract((p.x + p.y) * 70.0)) * (1.0 - isLand) * ss(0.47, 0.4, land);
  col = mix(col, c0, hatch * 0.25);
  vec2 g = abs(fract(p * 3.0) - 0.5) / fwidth(p * 3.0);
  col = mix(col, c2 * 0.6, (1.0 - clamp(min(g.x, g.y), 0.0, 1.0)) * 0.18);
  float progress = mod(t * 0.1, 2.4) - 1.1;
  float path = 0.18 * sin(p.x * 2.4 + 1.0) - 0.04;
  float route = ss(0.008, 0.002, abs(p.y - path)) * step(0.5, fract(p.x * 16.0)) * step(p.x, progress);
  col = mix(col, c0 * 0.4, route * 0.9);
  float mark = ss(0.02, 0.012, length(p - vec2(progress, 0.18 * sin(progress * 2.4 + 1.0) - 0.04)));
  col = mix(col, c2, mark);
  vec2 rose = p - vec2(-0.58, -0.42);
  float ra = atan(rose.y, rose.x) + t * 0.05;
  float star = length(rose) - 0.11 * (0.3 + 0.7 * pow(abs(cos(ra * 2.0)), 6.0));
  col = mix(col, c2 * 0.85, ss(0.004, -0.004, star) * 0.7);
  return col;
}

// 13, comedy: confetti tumbling over a spinning sunburst.
vec3 confetti(vec2 p, float t, vec3 c0, vec3 c1, vec3 c2) {
  p += uPointer * 0.05;
  float a = atan(p.y, p.x);
  float stripes = ss(-0.05, 0.05, sin(a * 12.0 + t * 0.5));
  vec3 col = mix(c0, mix(c0, c1, 0.4), stripes) + c1 * 0.18 * ss(0.9, 0.0, length(p));
  for (int layer = 0; layer < 3; layer++) {
    float fl = float(layer);
    float scale = 5.0 + fl * 3.0;
    vec2 q = p * scale;
    q.y += t * (0.6 + fl * 0.3);
    vec2 cell = floor(q);
    float h = hash(cell + fl * 3.1);
    vec2 f = fract(q) - 0.5;
    f.x += sin(t * 2.0 + h * TAU) * 0.18;
    float spin = t * (1.5 + h * 3.0) + h * TAU;
    vec2 r = mat2(cos(spin), -sin(spin), sin(spin), cos(spin)) * f;
    r.y /= max(abs(sin(t * 3.0 + h * 9.0)), 0.15);
    float piece = ss(0.15, 0.13, abs(r.x)) * ss(0.07, 0.05, abs(r.y)) * step(0.45, h);
    float pick = hash(cell + 7.7);
    vec3 tint = pick < 0.33 ? c1 : (pick < 0.66 ? c2 : vec3(c2.b, c1.r, c2.r));
    col = mix(col, tint, piece * (0.95 - fl * 0.2));
  }
  return col;
}

vec3 scene(int id, vec2 p, float t, vec3 c0, vec3 c1, vec3 c2, sampler2D tex, float hasCover) {
  if (id == 1) return tunnel(p, t, c0, c1, c2);
  if (id == 2) return cover(p, t, c0, c1, c2, tex, hasCover);
  if (id == 3) return blobs(p, t, c0, c1, c2);
  if (id == 4) return rays(p, t, c0, c1, c2);
  if (id == 5) return horizon(p, t, c0, c1, c2);
  if (id == 6) return cells(p, t, c0, c1, c2);
  if (id == 7) return warp(p, t, c0, c1, c2);
  if (id == 8) return aurora(p, t, c0, c1, c2);
  if (id == 9) return fog(p, t, c0, c1, c2);
  if (id == 10) return hearts(p, t, c0, c1, c2);
  if (id == 11) return rain(p, t, c0, c1, c2);
  if (id == 12) return oldMap(p, t, c0, c1, c2);
  if (id == 13) return confetti(p, t, c0, c1, c2);
  return nebula(p, t, c0, c1, c2);
}

void main() {
  vec2 p = (gl_FragCoord.xy - 0.5 * uRes) / uRes.y;
  // Each kick drum pumps the frame: a small zoom in and a lift in light.
  p *= 1.0 - uBeat * 0.025;
  float r = length(p);
  // A tap sends a ripple out from the centre.
  p += (r > 0.0 ? p / r : vec2(0.0)) * sin(r * 28.0 - (1.0 - uPulse) * 18.0) * 0.012 * uPulse;
  vec3 col = scene(uSceneB, p, uTime, uPalB[0], uPalB[1], uPalB[2], uCoverB, uHasCoverB);
  if (uMix < 0.999) {
    vec3 from = scene(uSceneA, p, uTime, uPalA[0], uPalA[1], uPalA[2], uCoverA, uHasCoverA);
    float front = fbm(p * 2.5 + 11.0) * 0.6 + (r * 0.55);
    float edge = uMix * 1.3 - 0.15;
    float reveal = ss(edge + 0.06, edge - 0.06, front);
    float seam = ss(0.08, 0.0, abs(front - edge));
    col = mix(from, col, reveal) + seam * uPalB[2] * 1.5;
  }
  col *= 1.0 + uPulse * 0.25 + uBeat * 0.16;
  col *= ss(1.35, 0.35, r);
  col += (hash(gl_FragCoord.xy + fract(uTime) * 100.0) - 0.5) * 0.035;
  outColor = vec4(pow(max(col, 0.0), vec3(0.9)), 1.0);
}
`;

const PARTICLE_VERTEX = `#version 300 es
uniform float uTime;
uniform vec2 uRes;
uniform float uScale;
uniform int uMode;
out float vAlpha;
out float vHue;
// The sprite's centre and radius in pixels. Some renderers report a constant
// gl_PointCoord, so the disc is drawn from gl_FragCoord instead.
flat out vec2 vCenter;
flat out float vRadius;
vec3 hash3(float n) {
  return fract(sin(vec3(n, n + 1.0, n + 2.0) * vec3(43758.5453, 22578.1459, 19642.3490)));
}
void main() {
  float id = float(gl_VertexID);
  vec3 h = hash3(id * 0.731);
  float life;
  vec3 world;
  if (uMode == 2) {
    // Falling, like rain.
    life = fract(h.x + uTime * (0.3 + 0.25 * h.y));
    world = vec3((h.z - 0.5) * 4.0 - life * 0.6, (0.5 - life) * 3.4, (h.y - 0.5) * 2.4);
  } else if (uMode == 3) {
    // Flung out of the centre, like stars at warp.
    life = fract(h.x + uTime * (0.2 + 0.35 * h.y));
    float a = h.z * 6.2831;
    float reach = life * life * 3.0;
    world = vec3(cos(a) * reach, sin(a) * reach, 2.2 - life * 2.0);
  } else if (uMode == 4) {
    // Drifting sideways, like dust or ash.
    life = fract(h.x + uTime * (0.02 + 0.03 * h.y));
    world = vec3((life - 0.5) * 5.0, (h.z - 0.5) * 3.0 + sin(uTime * 0.4 + id) * 0.08, (h.y - 0.5) * 2.4);
  } else {
    // A rising swirl; mode 1 turns slower, for motes and fireflies.
    float calm = uMode == 1 ? 0.3 : 1.0;
    life = fract(h.x + uTime * (0.025 + 0.04 * h.y) * (uMode == 1 ? 0.7 : 1.0));
    float angle = h.z * 6.2831 + uTime * (0.15 + 0.25 * h.y) * calm * (h.x > 0.5 ? 1.0 : -1.0);
    float radius = mix(0.25, 1.9, h.y);
    world = vec3(cos(angle) * radius, (life - 0.5) * 3.2, sin(angle) * radius);
  }
  float z = world.z + 2.6;
  vec2 screen = world.xy / z * 1.7;
  screen.x *= uRes.y / uRes.x;
  gl_Position = vec4(screen, 0.0, 1.0);
  gl_PointSize = (1.5 + h.z * 4.5) * uScale / z * 2.2;
  vCenter = (screen * 0.5 + 0.5) * uRes;
  vRadius = gl_PointSize * 0.5;
  vAlpha = sin(life * 3.14159) * (0.45 + 0.55 * sin(uTime * 4.0 + id));
  vHue = h.y;
}
`;

const PARTICLE_FRAGMENT = `#version 300 es
precision highp float;
uniform vec3 uGlow[3];
in float vAlpha;
in float vHue;
flat in vec2 vCenter;
flat in float vRadius;
out vec4 outColor;
// smoothstep with its edges in either order. GLSL leaves edge0 >= edge1
// undefined, and a falling edge is what most of these scenes want.
float ss(float a, float b, float x) {
  return a < b ? smoothstep(a, b, x) : 1.0 - smoothstep(b, a, x);
}
void main() {
  float distance = length(gl_FragCoord.xy - vCenter) / max(vRadius, 1.0);
  float disk = ss(1.0, 0.0, distance);
  disk *= disk;
  vec3 col = mix(uGlow[1], uGlow[2], vHue);
  outColor = vec4(col * disk * max(vAlpha, 0.0) * 0.8, 1.0);
}
`;

const PARTICLE_COUNT = 2400;

/** How the points move over each scene: 1 rise, 2 fall, 3 warp, 4 drift, else swirl. */
const PARTICLE_MODES: Record<number, number> = {
  [SCENES.warp]: 3,
  [SCENES.aurora]: 1,
  [SCENES.fog]: 4,
  [SCENES.hearts]: 1,
  [SCENES.rain]: 2,
  [SCENES.map]: 4
};
const TRANSITION_MS = 1100;
const PULSE_MS = 900;

export type WrappedRenderer = {
  /** Move to a slide's scene. A cover is a same-origin image URL (data or blob). */
  show(scene: SceneName, palette: PaletteName, coverUrl?: string | null, instant?: boolean): void;
  pulse(): void;
  /** A beat from the soundtrack, 0 to 1. */
  beat(strength: number): void;
  pointer(x: number, y: number): void;
  setPaused(paused: boolean): void;
  /** Draw the frame at a given clock time, for a renderer made with `manual`. */
  renderAt(seconds: number): HTMLCanvasElement;
  dispose(): void;
};

type Layer = { scene: number; palette: PaletteName; cover: WebGLTexture | null; coverUrl: string | null };

type Programs = {
  backdrop: WebGLProgram;
  particles: WebGLProgram;
  vao: WebGLVertexArrayObject;
  emptyVao: WebGLVertexArrayObject;
  buffer: WebGLBuffer | null;
  blank: WebGLTexture;
  uniforms: Record<string, WebGLUniformLocation | null>;
  particleUniforms: Record<string, WebGLUniformLocation | null>;
};

function compile(gl: WebGL2RenderingContext, type: number, source: string) {
  const shader = gl.createShader(type)!;
  gl.shaderSource(shader, source);
  gl.compileShader(shader);
  if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS) && !gl.isContextLost()) {
    throw new Error(gl.getShaderInfoLog(shader) ?? "shader failed to compile");
  }
  return shader;
}

function link(gl: WebGL2RenderingContext, vertex: string, fragment: string) {
  const program = gl.createProgram()!;
  const shaders = [compile(gl, gl.VERTEX_SHADER, vertex), compile(gl, gl.FRAGMENT_SHADER, fragment)];
  for (const shader of shaders) gl.attachShader(program, shader);
  gl.bindAttribLocation(program, 0, "aPos");
  gl.linkProgram(program);
  // A linked program keeps what it needs; the shaders go when the program does.
  for (const shader of shaders) gl.deleteShader(shader);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS) && !gl.isContextLost()) {
    throw new Error(gl.getProgramInfoLog(program) ?? "program failed to link");
  }
  return program;
}

function locations(gl: WebGL2RenderingContext, program: WebGLProgram, names: string[]) {
  return Object.fromEntries(names.map((name) => [name, gl.getUniformLocation(program, name)]));
}

function release(gl: WebGL2RenderingContext, programs: Programs) {
  gl.deleteProgram(programs.backdrop);
  gl.deleteProgram(programs.particles);
  gl.deleteVertexArray(programs.vao);
  gl.deleteVertexArray(programs.emptyVao);
  gl.deleteBuffer(programs.buffer);
  gl.deleteTexture(programs.blank);
}

function build(gl: WebGL2RenderingContext): Programs {
  const backdrop = link(gl, VERTEX, FRAGMENT);
  const particles = link(gl, PARTICLE_VERTEX, PARTICLE_FRAGMENT);
  const vao = gl.createVertexArray()!;
  gl.bindVertexArray(vao);
  const buffer = gl.createBuffer();
  gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
  gl.enableVertexAttribArray(0);
  gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
  const emptyVao = gl.createVertexArray()!;
  gl.bindVertexArray(null);
  const blank = gl.createTexture()!;
  gl.bindTexture(gl.TEXTURE_2D, blank);
  gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, 1, 1, 0, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array([0, 0, 0, 255]));
  return {
    backdrop,
    particles,
    vao,
    emptyVao,
    buffer,
    blank,
    uniforms: locations(gl, backdrop, [
      "uRes", "uTime", "uMix", "uPulse", "uBeat", "uPointer", "uSceneA", "uSceneB", "uPalA", "uPalB",
      "uCoverA", "uCoverB", "uHasCoverA", "uHasCoverB"
    ]),
    particleUniforms: locations(gl, particles, ["uTime", "uRes", "uScale", "uGlow", "uMode"])
  };
}

// Built once per palette: the uniforms are uploaded every frame.
const flatPalettes = new Map<PaletteName, Float32Array>();
function flatPalette(name: PaletteName) {
  let flat = flatPalettes.get(name);
  if (!flat) {
    flat = new Float32Array(PALETTES[name].flat());
    flatPalettes.set(name, flat);
  }
  return flat;
}

/**
 * Start the backdrop on a canvas, or return null where WebGL2 is missing so
 * the caller can paint a plain gradient instead.
 */
export function createWrappedRenderer(
  canvas: HTMLCanvasElement,
  options: {
    reducedMotion: boolean;
    /** Render at this many pixels instead of following the canvas's layout size. */
    size?: { width: number; height: number };
    /** Draw only when asked, through renderAt; there is no animation loop. */
    manual?: boolean;
    /** With `manual`: the last picture is out of date, because a cover or the context arrived. */
    onStale?: () => void;
  }
): WrappedRenderer | null {
  const gl = canvas.getContext("webgl2", {
    antialias: false,
    alpha: false,
    depth: false,
    stencil: false,
    powerPreference: "high-performance",
    preserveDrawingBuffer: false
  });
  if (!gl) return null;
  let programs: Programs | null;
  try {
    programs = build(gl);
  } catch (error) {
    console.warn("Wrapped backdrop unavailable", error);
    return null;
  }

  // Covers are kept as images so they can be uploaded again after a context loss.
  const images = new Map<string, HTMLImageElement>();
  const textures = new Map<string, WebGLTexture>();
  let from: Layer = { scene: SCENES.nebula, palette: "ember", cover: null, coverUrl: null };
  let to: Layer = { ...from };
  let transitionStart = -Infinity;
  let pulseStart = -Infinity;
  let beatStart = -Infinity;
  let beatStrength = 0;
  let pointerTarget = [0, 0];
  const pointerNow = [0, 0];
  let paused = false;
  let disposed = false;
  let frame = 0;
  let clock = 0;
  let lastFrame = performance.now();
  // Render resolution adapts: slow frames lower it, so a weak phone keeps its
  // frame rate instead of the effect stuttering.
  // A fixed size scales the particles as if on a phone of about that height.
  const deviceScale = options.size ? options.size.height / 860 : Math.min(window.devicePixelRatio || 1, 1.75);
  let quality = 1;
  let slowFrames = 0;
  let fastFrames = 0;

  const textureFor = (url: string | null): WebGLTexture | null => {
    if (!url || !programs) return null;
    const cached = textures.get(url);
    if (cached) return cached;
    const image = images.get(url);
    if (!image) return null;
    const texture = gl.createTexture()!;
    gl.bindTexture(gl.TEXTURE_2D, texture);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, image);
    gl.generateMipmap(gl.TEXTURE_2D);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    // Mirrored so the kaleidoscope never shows a seam.
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.MIRRORED_REPEAT);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.MIRRORED_REPEAT);
    textures.set(url, texture);
    return texture;
  };

  const resize = () => {
    if (options.size) {
      if (canvas.width !== options.size.width) canvas.width = options.size.width;
      if (canvas.height !== options.size.height) canvas.height = options.size.height;
      return;
    }
    const width = Math.max(1, Math.round(canvas.clientWidth * deviceScale * quality));
    const height = Math.max(1, Math.round(canvas.clientHeight * deviceScale * quality));
    if (canvas.width !== width || canvas.height !== height) {
      canvas.width = width;
      canvas.height = height;
    }
  };

  const draw = (now: number) => {
    if (!programs || gl.isContextLost()) return;
    resize();
    const { backdrop, particles, uniforms: u, particleUniforms: pu } = programs;
    const mix = Math.min(1, Math.max(0, (now - transitionStart) / TRANSITION_MS));
    const eased = mix < 0.5 ? 4 * mix ** 3 : 1 - (-2 * mix + 2) ** 3 / 2;
    const pulse = Math.max(0, 1 - (now - pulseStart) / PULSE_MS);
    for (const axis of [0, 1]) pointerNow[axis] += (pointerTarget[axis] - pointerNow[axis]) * 0.05;

    gl.viewport(0, 0, canvas.width, canvas.height);
    gl.disable(gl.BLEND);
    gl.useProgram(backdrop);
    gl.bindVertexArray(programs.vao);
    gl.uniform2f(u.uRes, canvas.width, canvas.height);
    gl.uniform1f(u.uTime, clock);
    gl.uniform1f(u.uMix, eased);
    gl.uniform1f(u.uPulse, pulse * pulse);
    const beat = Math.max(0, 1 - (now - beatStart) / 260) * beatStrength;
    gl.uniform1f(u.uBeat, options.reducedMotion ? 0 : beat * beat);
    gl.uniform2f(u.uPointer, pointerNow[0], pointerNow[1]);
    gl.uniform1i(u.uSceneA, from.scene);
    gl.uniform1i(u.uSceneB, to.scene);
    gl.uniform3fv(u.uPalA, flatPalette(from.palette));
    gl.uniform3fv(u.uPalB, flatPalette(to.palette));
    from.cover = textureFor(from.coverUrl);
    to.cover = textureFor(to.coverUrl);
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, from.cover ?? programs.blank);
    gl.activeTexture(gl.TEXTURE1);
    gl.bindTexture(gl.TEXTURE_2D, to.cover ?? programs.blank);
    gl.uniform1i(u.uCoverA, 0);
    gl.uniform1i(u.uCoverB, 1);
    gl.uniform1f(u.uHasCoverA, from.cover ? 1 : 0);
    gl.uniform1f(u.uHasCoverB, to.cover ? 1 : 0);
    gl.drawArrays(gl.TRIANGLES, 0, 3);

    if (!options.reducedMotion) {
      gl.enable(gl.BLEND);
      gl.blendFunc(gl.ONE, gl.ONE);
      gl.useProgram(particles);
      gl.bindVertexArray(programs.emptyVao);
      gl.uniform1f(pu.uTime, clock);
      gl.uniform2f(pu.uRes, canvas.width, canvas.height);
      gl.uniform1f(pu.uScale, deviceScale * quality * 2);
      gl.uniform3fv(pu.uGlow, flatPalette(to.palette));
      gl.uniform1i(pu.uMode, PARTICLE_MODES[to.scene] ?? 0);
      gl.drawArrays(gl.POINTS, 0, PARTICLE_COUNT);
    }
    gl.bindVertexArray(null);
  };

  const loop = (now: number) => {
    frame = 0;
    if (disposed || paused) return;
    const elapsed = Math.min(100, now - lastFrame);
    lastFrame = now;
    clock += (elapsed / 1000) * (options.reducedMotion ? 0.15 : 1);
    if (elapsed > 26) slowFrames += 1;
    else if (elapsed < 18) fastFrames += 1;
    if (slowFrames > 20 && quality > 0.5) {
      quality = Math.max(0.5, quality - 0.15);
      slowFrames = 0;
      fastFrames = 0;
    } else if (fastFrames > 240 && quality < 1) {
      quality = Math.min(1, quality + 0.1);
      slowFrames = 0;
      fastFrames = 0;
    }
    draw(now);
    frame = requestAnimationFrame(loop);
  };

  const start = () => {
    if (frame || disposed || paused || options.manual) return;
    lastFrame = performance.now();
    frame = requestAnimationFrame(loop);
  };
  const stop = () => {
    if (frame) cancelAnimationFrame(frame);
    frame = 0;
  };

  const onVisibility = () => (document.hidden ? stop() : start());
  const onLost = (event: Event) => {
    event.preventDefault();
    stop();
    programs = null;
    textures.clear();
  };
  const onRestored = () => {
    try {
      programs = build(gl);
      start();
      options.onStale?.();
    } catch (error) {
      console.warn("Wrapped backdrop could not recover", error);
    }
  };
  document.addEventListener("visibilitychange", onVisibility);
  canvas.addEventListener("webglcontextlost", onLost);
  canvas.addEventListener("webglcontextrestored", onRestored);
  start();

  return {
    show(scene, palette, coverUrl = null, instant = false) {
      const now = performance.now();
      // A slide skipped mid-transition dissolves from the slide it was heading to.
      from = { ...to };
      to = { scene: SCENES[scene], palette, cover: null, coverUrl: coverUrl ?? null };
      transitionStart = instant ? -Infinity : now;
      if (instant) from = { ...to };
      if (coverUrl && !images.has(coverUrl)) {
        void loadImage(coverUrl)
          .then((image) => {
            if (disposed) return;
            images.set(coverUrl, image);
            options.onStale?.();
          })
          .catch(() => undefined);
      }
      if (paused) draw(now);
    },
    pulse() {
      pulseStart = performance.now();
    },
    beat(strength) {
      beatStart = performance.now();
      beatStrength = strength;
    },
    pointer(x, y) {
      pointerTarget = [x, y];
    },
    setPaused(next) {
      paused = next;
      if (paused) stop();
      else start();
    },
    renderAt(seconds) {
      clock = seconds;
      draw(performance.now());
      return canvas;
    },
    dispose() {
      disposed = true;
      stop();
      document.removeEventListener("visibilitychange", onVisibility);
      canvas.removeEventListener("webglcontextlost", onLost);
      canvas.removeEventListener("webglcontextrestored", onRestored);
      for (const texture of textures.values()) gl.deleteTexture(texture);
      textures.clear();
      images.clear();
      if (programs) release(gl, programs);
      programs = null;
      // A canvas that left the page will not draw again, so hand its context back now.
      // One still on the page (a remount in development) gets the same context next time.
      if (!canvas.isConnected) gl.getExtension("WEBGL_lose_context")?.loseContext();
    }
  };
}
