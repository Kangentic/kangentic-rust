attribute vec3 tint;
attribute float size;
uniform float glow;
uniform float unused;
varying vec3 seen;
void main() {
  vec4 at = modelViewMatrix * vec4(position, 1.0);
  seen = tint * glow;
  gl_PointSize = size * 240.0 / -at.z;
  gl_Position = projectionMatrix * at;
}
