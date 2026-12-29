attribute float strength;
varying float seen;
void main() {
  seen = strength;
  gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
}
