#version 450
// SPDX-License-Identifier: LicenseRef-SRSL-1.1
// Full target triangle; fragment shader clips to glyph bounds.
void main() {
    vec2 pos = vec2((gl_VertexIndex << 1) & 2, gl_VertexIndex & 2);
    gl_Position = vec4(pos * 2.0 - 1.0, 0.0, 1.0);
}
