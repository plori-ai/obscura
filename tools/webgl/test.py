import hashlib
import json
import os
import re
import subprocess
import tempfile
from pathlib import Path

root = Path(__file__).resolve().parents[2]
binary = Path(os.environ.get("OBSCURA_BIN", root / "target/release/obscura")).resolve()


def render(page, width, height):
    with tempfile.TemporaryDirectory() as tmp:
        movie = Path(tmp) / "scene.mp4"
        run = subprocess.run([binary, "render", page, movie, "--width", str(width), "--height", str(height),
                              "--oracle"], capture_output=True, text=True, timeout=45)
        assert run.returncode == 0, run.stderr + run.stdout
        hashes = re.findall(r"rgba-sha256 (\w+)", run.stderr)
        assert len(hashes) == json.loads(run.stdout)["frames"]
        assert not re.search(r"delivered_mismatch=[1-9]", run.stderr)
        return hashes


scene = root / "render-repros/video-webgl.html"
frames = render(scene, 320, 180)
assert len(set(render(root / "render-repros/webgl/uploads.html", 64, 64))) == 2
assert len(set(frames)) > 6 and frames == render(scene, 320, 180)

checks = """<!doctype html>
<style>
body { margin:0; background:black }
main { width:6px; height:8px; overflow:hidden }
canvas { display:block; width:8px; height:8px }
aside { position:absolute; left:0; top:0; width:2px; height:2px; background:lime }
</style>
<main><canvas width="4" height="4"></canvas></main><aside></aside>
<script>
window.DUR = 1;
window.FPS = 2;
function check(ok, detail) { if (!ok) throw Error(detail); }
window.READY = (async () => {
  const canvas = document.querySelector('canvas');
  const gl = canvas.getContext('webgl2', {antialias:false, depth:false, premultipliedAlpha:PREMULT});
  const second = document.createElement('canvas');
  const other = second.getContext('webgl', {alpha:false, antialias:true, stencil:true, preserveDrawingBuffer:true});
  check(gl && other && other === second.getContext('experimental-webgl'), 'context');
  check(canvas.getContext('2d') === null && canvas.getContext('webgl') === null, 'exclusive');
  check(!document.createElement('canvas').getContext('webgl2', {failIfMajorPerformanceCaveat:true}), 'software');
  for (const context of [gl, other]) {
    const attrs = context.getContextAttributes();
    for (const [key, param] of [['alpha','ALPHA_BITS'],['depth','DEPTH_BITS'],['stencil','STENCIL_BITS'],['antialias','SAMPLES']])
      check(attrs[key] === (context.getParameter(context[param]) > 0), key);
    check(attrs.preserveDrawingBuffer === (context === other), 'preserve');
    check(attrs.alpha === (context === gl) && attrs.stencil === (context === other), 'config');
    check(attrs.antialias === (context === other) && attrs.depth === (context === other), 'samples');
    check(!Object.keys(context).length && context.canvas.getContext('2d') === null, 'private');
    for (const ext of context.getSupportedExtensions()) {
      const object = context.getExtension(ext);
      check(object && object === context.getExtension(ext.toUpperCase()), ext);
    }
    check(context.getError() === 0, 'extensions');
  }
  check(gl.getContextAttributes().premultipliedAlpha === PREMULT, 'alpha mode');
  check(gl instanceof WebGL2RenderingContext && other instanceof WebGLRenderingContext, 'version');
  check(typeof other.createVertexArray === 'undefined', 'ES2');
  check(Function.prototype.toString.call(gl.clear) === 'function clear() { [native code] }', 'method');
  check(gl.clear.length === 1 && !Object.getOwnPropertyDescriptor(gl.constructor.prototype, 'SAMPLES').writable, 'descriptor');
  const program = gl.createProgram();
  const shader = gl.createShader(gl.VERTEX_SHADER);
  gl.shaderSource(shader, '#version 300 es\\nuniform float x; out float value; void main(){value=x;gl_Position=vec4(x);}');
  gl.compileShader(shader);
  gl.attachShader(program,shader);
  const fragment = gl.createShader(gl.FRAGMENT_SHADER);
  gl.shaderSource(fragment, '#version 300 es\\nprecision highp float; out vec4 color; void main(){color=vec4(1.);}');
  gl.compileShader(fragment);
  gl.attachShader(program,fragment);
  gl.transformFeedbackVaryings(program,['value'],gl.INTERLEAVED_ATTRIBS);
  gl.linkProgram(program);
  check(gl.getProgramParameter(program,gl.LINK_STATUS),gl.getProgramInfoLog(program));
  check(gl.getTransformFeedbackVarying(program,0).name === 'value', 'varyings');
  const indices = gl.getUniformIndices(program,['x']);
  check(gl.getActiveUniforms(program,indices,gl.UNIFORM_TYPE)[0] === gl.FLOAT, 'uniform indices');
  const b = gl.createBuffer();
  check(b instanceof WebGLBuffer && b instanceof WebGLObject && !Reflect.ownKeys(b).length, 'buffer');
  gl.bindBuffer(gl.ARRAY_BUFFER,b);
  gl.bufferData(gl.ARRAY_BUFFER, 2 ** 40, gl.STATIC_DRAW);
  check(gl.getError() === gl.OUT_OF_MEMORY, 'oversized allocation');
  gl.bufferData(gl.ARRAY_BUFFER, 32, gl.STATIC_DRAW);
  check(gl.getBufferParameter(gl.ARRAY_BUFFER, gl.BUFFER_SIZE) === 32, 'allocation recovery');
  check(gl.getParameter(gl.ARRAY_BUFFER_BINDING) === b, 'identity');
  for (const dimension of ['2D','CUBE_MAP','3D','2D_ARRAY']) {
    const texture = gl.createTexture();
    gl.bindTexture(gl['TEXTURE_' + dimension],texture);
    check(gl.getParameter(gl['TEXTURE_BINDING_' + dimension]) === texture, 'texture binding');
    gl.deleteTexture(texture);
    check(gl.getParameter(gl['TEXTURE_BINDING_' + dimension]) === null, 'texture deletion');
  }
  const volume = gl.createTexture();
  gl.bindTexture(gl.TEXTURE_3D, volume);
  gl.texStorage3D(gl.TEXTURE_3D, 1, gl.RGBA8, 1024, 1024, 1024);
  check(gl.getError() === gl.OUT_OF_MEMORY, 'oversized volume');
  gl.texStorage3D(gl.TEXTURE_3D, 1, gl.RGBA8, 8, 8, 8);
  check(!gl.getError(), 'volume recovery');
  gl.deleteTexture(volume);
  const feedback = gl.createBuffer();
  gl.bindBufferBase(gl.TRANSFORM_FEEDBACK_BUFFER,0,feedback);
  check(gl.getParameter(gl.TRANSFORM_FEEDBACK_BUFFER_BINDING) === feedback, 'feedback binding');
  check(gl.getIndexedParameter(gl.TRANSFORM_FEEDBACK_BUFFER_BINDING,0) === feedback, 'indexed binding');
  other.bindBuffer(other.ARRAY_BUFFER,b);
  check(other.getError() === other.INVALID_OPERATION, 'ownership');
  second.width = 11;
  second.height = 7;
  check(other.drawingBufferWidth === 11 && other.drawingBufferHeight === 7, 'resize');
  other.clearColor(0,0,1,1);
  other.clear(other.COLOR_BUFFER_BIT);
  check(second.toDataURL().startsWith('data:image/png'), 'export');
  const fbo = gl.createFramebuffer();
  function read(context) {
    const pixel = new Uint8Array(4);
    context.readPixels(0,0,1,1,context.RGBA,context.UNSIGNED_BYTE,pixel);
    return pixel;
  }
  window.seek = t => {
    if (t > 0) {
      check(gl.getParameter(gl.READ_FRAMEBUFFER_BINDING) === fbo, 'framebuffer');
      check(gl.getParameter(gl.PACK_ROW_LENGTH) === 9, 'pack state');
      gl.bindFramebuffer(gl.READ_FRAMEBUFFER,null);
      gl.pixelStorei(gl.PACK_ROW_LENGTH,0);
      check(read(gl).every(x=>x===0), 'discard');
      check(read(other)[2] === 255, 'retained');
    }
    gl.clearColor(PREMULT ? 0.5 : 1,0,0,0.5);
    gl.clear(gl.COLOR_BUFFER_BIT);
    gl.bindFramebuffer(gl.READ_FRAMEBUFFER,fbo);
    gl.pixelStorei(gl.PACK_ROW_LENGTH,9);
    check(!gl.getError() && !other.getError(), 'GL error');
  };
})();
</script>"""
expected = bytearray()
for y in range(8):
    for x in range(8):
        expected.extend([0, 255, 0, 255] if x < 2 and y < 2 else [128 if x < 6 else 0, 0, 0, 255])
with tempfile.TemporaryDirectory() as tmp:
    page = Path(tmp) / "page.html"
    for alpha in ("true", "false"):
        page.write_text(checks.replace("PREMULT", alpha))
        hashes = render(page, 8, 8)
        assert hashes == [hashlib.sha256(expected).hexdigest()] * 2, hashes
