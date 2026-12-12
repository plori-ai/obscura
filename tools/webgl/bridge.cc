#include "webgl_rendering_context.h"
#include "webgl_extensions.h"

#include <algorithm>
#include <charconv>
#include <cmath>
#include <cstring>
#include <deque>
#include <map>
#include <stdexcept>
#include <string>
#include <vector>

using nodejsgl::WebGLRenderingContext;

struct napi_value__ {
  napi_valuetype type = napi_undefined;
  double number = 0;
  std::string text;
  bool array = false;
  std::vector<napi_value> elements;
  std::map<std::string, napi_value> properties;
  void* data = nullptr;
  size_t length = 0;
  int typed = -1;
  napi_finalize finalize = nullptr;
};

struct napi_callback_info__ {
  std::vector<napi_value> args;
};

struct napi_env__ {
  napi_value__ receiver;
  std::deque<napi_value__> values;
  std::map<uint64_t, napi_value__> handles;
  uint64_t next_handle = 1;
  std::string result;
  bool failed = false;
  bool es3 = false, alpha = false, preserve = false, premultiplied = false, dirty = false;

  napi_value make(napi_valuetype type, double number = 0) {
    auto& v = values.emplace_back();
    v.type = type;
    v.number = number;
    return &v;
  }

  ~napi_env__() {
    for (auto& [id, v] : handles) {
      if (v.finalize) v.finalize(this, v.data, nullptr);
    }
    if (receiver.finalize) receiver.finalize(this, receiver.data, nullptr);
  }
};

static std::map<std::string, napi_callback> methods;

napi_status napi_define_class(napi_env env, const char* name, size_t, napi_callback ctor,
                              void*, size_t count, const napi_property_descriptor* props,
                              napi_value* out) {
  if (!strcmp(name, "WebGLRenderingContext")) methods.emplace("create", ctor);
  for (size_t i = 0; i < count; ++i) {
    auto& p = props[i];
    if (p.method || p.getter) methods.emplace(p.utf8name, p.method ? p.method : p.getter);
  }
  *out = env->make(napi_function);
  return napi_ok;
}

napi_status napi_get_cb_info(napi_env env, napi_callback_info info, size_t* argc,
                             napi_value* args, napi_value* self, void**) {
  if (self) *self = &env->receiver;
  if (argc) {
    if (args) {
      for (size_t i = 0; i < *argc; ++i)
        args[i] = i < info->args.size() ? info->args[i] : env->make(napi_undefined);
    }
    *argc = info->args.size();
  }
  return napi_ok;
}

napi_status napi_get_new_target(napi_env env, napi_callback_info, napi_value* out) {
  *out = &env->receiver;
  return napi_ok;
}

napi_status napi_wrap(napi_env, napi_value v, void* data, napi_finalize finalize,
                      void*, napi_ref* out) {
  v->data = data;
  v->finalize = finalize;
  if (out) *out = nullptr;
  return napi_ok;
}

napi_status napi_unwrap(napi_env, napi_value v, void** out) {
  if (!v || !v->finalize) return napi_invalid_arg;
  *out = v->data;
  return napi_ok;
}

napi_status napi_create_reference(napi_env, napi_value v, uint32_t, napi_ref* out) {
  *out = reinterpret_cast<napi_ref>(v);
  return napi_ok;
}

napi_status napi_get_reference_value(napi_env, napi_ref ref, napi_value* out) {
  if (!ref) return napi_invalid_arg;
  *out = reinterpret_cast<napi_value>(ref);
  return napi_ok;
}

napi_status napi_delete_reference(napi_env, napi_ref) { return napi_ok; }

napi_status napi_new_instance(napi_env env, napi_value ctor, size_t argc, const napi_value*, napi_value* out) {
  if (argc || ctor->type != napi_function) return napi_invalid_arg;
  return napi_create_object(env, out);
}

napi_status napi_call_function(napi_env, napi_value, napi_value, size_t,
                               const napi_value*, napi_value*) {
  return napi_invalid_arg;
}

napi_status napi_define_properties(napi_env, napi_value, size_t, const napi_property_descriptor*) {
  return napi_invalid_arg;
}

napi_status napi_throw_error(napi_env env, const char*, const char*) {
  env->failed = true;
  return napi_ok;
}

napi_status napi_is_exception_pending(napi_env env, bool* out) {
  *out = env->failed;
  return napi_ok;
}

napi_status napi_get_last_error_info(napi_env, const napi_extended_error_info** out) {
  static const napi_extended_error_info error = {};
  *out = &error;
  return napi_ok;
}

napi_status napi_typeof(napi_env, napi_value v, napi_valuetype* out) {
  *out = v ? v->type : napi_undefined;
  return napi_ok;
}

napi_status napi_get_null(napi_env env, napi_value* out) {
  *out = env->make(napi_null);
  return napi_ok;
}

napi_status napi_get_boolean(napi_env env, bool value, napi_value* out) {
  *out = env->make(napi_boolean, value);
  return napi_ok;
}

napi_status napi_get_value_bool(napi_env, napi_value v, bool* out) {
  *out = v->number != 0;
  return napi_ok;
}

napi_status napi_create_double(napi_env env, double n, napi_value* out) {
  *out = env->make(napi_number, n);
  return napi_ok;
}

napi_status napi_create_int32(napi_env env, int32_t n, napi_value* out) {
  return napi_create_double(env, n, out);
}

napi_status napi_create_uint32(napi_env env, uint32_t n, napi_value* out) {
  return napi_create_double(env, n, out);
}

napi_status napi_create_int64(napi_env env, int64_t n, napi_value* out) {
  return napi_create_double(env, n, out);
}

napi_status napi_get_value_double(napi_env, napi_value v, double* out) {
  *out = v->number;
  return napi_ok;
}

napi_status napi_get_value_uint32(napi_env, napi_value v, uint32_t* out) {
  double n = v->number;
  *out = std::isfinite(n) ? static_cast<int64_t>(std::fmod(n, 4294967296.0)) : 0;
  return napi_ok;
}

napi_status napi_get_value_int32(napi_env env, napi_value v, int32_t* out) {
  uint32_t n;
  napi_get_value_uint32(env, v, &n);
  *out = static_cast<int32_t>(n);
  return napi_ok;
}

napi_status napi_coerce_to_number(napi_env env, napi_value v, napi_value* out) {
  return napi_create_double(env, v->number, out);
}

napi_status napi_create_string_utf8(napi_env env, const char* str, size_t len, napi_value* out) {
  *out = env->make(napi_string);
  (*out)->text.assign(str, len == NAPI_AUTO_LENGTH ? strlen(str) : len);
  return napi_ok;
}

napi_status napi_get_value_string_utf8(napi_env, napi_value v, char* buf, size_t size, size_t* out) {
  size_t n = v->text.size();
  if (buf) {
    n = std::min(n, size ? size - 1 : 0);
    if (size) {
      memcpy(buf, v->text.data(), n);
      buf[n] = 0;
    }
  }
  if (out) *out = n;
  return napi_ok;
}

napi_status napi_create_object(napi_env env, napi_value* out) {
  *out = env->make(napi_object);
  return napi_ok;
}

napi_status napi_set_named_property(napi_env, napi_value v, const char* key, napi_value value) {
  v->properties[key] = value;
  return napi_ok;
}

napi_status napi_has_named_property(napi_env, napi_value v, const char* key, bool* out) {
  *out = v->properties.count(key);
  return napi_ok;
}

napi_status napi_get_named_property(napi_env env, napi_value v, const char* key, napi_value* out) {
  auto it = v->properties.find(key);
  *out = it == v->properties.end() ? env->make(napi_undefined) : it->second;
  return napi_ok;
}

napi_status napi_is_array(napi_env, napi_value v, bool* out) {
  *out = v->array;
  return napi_ok;
}

napi_status napi_create_array_with_length(napi_env env, size_t length, napi_value* out) {
  *out = env->make(napi_object);
  (*out)->array = true;
  (*out)->elements.resize(length);
  return napi_ok;
}

napi_status napi_create_array(napi_env env, napi_value* out) {
  return napi_create_array_with_length(env, 0, out);
}

napi_status napi_get_array_length(napi_env, napi_value v, uint32_t* out) {
  *out = v->elements.size();
  return napi_ok;
}

napi_status napi_set_element(napi_env, napi_value v, uint32_t i, napi_value value) {
  if (i >= v->elements.size()) v->elements.resize(size_t(i) + 1);
  v->elements[i] = value;
  return napi_ok;
}

napi_status napi_get_element(napi_env, napi_value v, uint32_t i, napi_value* out) {
  if (i >= v->elements.size()) return napi_invalid_arg;
  *out = v->elements[i];
  return napi_ok;
}

napi_status napi_is_typedarray(napi_env, napi_value v, bool* out) {
  *out = v->typed >= 0;
  return napi_ok;
}

napi_status napi_get_typedarray_info(napi_env, napi_value v, napi_typedarray_type* type,
                                     size_t* length, void** data, napi_value* buffer,
                                     size_t* offset) {
  if (v->typed < 0) return napi_invalid_arg;
  if (type) *type = static_cast<napi_typedarray_type>(v->typed);
  if (length) *length = v->length;
  if (data) *data = v->data;
  if (buffer) *buffer = v;
  if (offset) *offset = 0;
  return napi_ok;
}

static void quote(std::string& out, const std::string& text) {
  constexpr char hex[] = "0123456789abcdef";
  out += '"';
  for (unsigned char c : text) {
    if (c < 32) {
      out += "\\u00";
      out += hex[c >> 4];
      out += hex[c & 15];
    } else {
      if (c == '"' || c == '\\') out += '\\';
      out += c;
    }
  }
  out += '"';
}

static void encode(std::string& out, napi_value v) {
  if (!v || v->type == napi_null || !std::isfinite(v->number)) {
    out += "null";
  } else if (v->type == napi_number) {
    char buf[64];
    out.append(buf, std::to_chars(buf, buf + sizeof(buf), v->number).ptr);
  } else if (v->type == napi_boolean) {
    out += v->number ? "true" : "false";
  } else if (v->type == napi_string) {
    quote(out, v->text);
  } else if (v->array) {
    out += '[';
    for (auto item : v->elements) {
      if (out.back() != '[') out += ',';
      encode(out, item);
    }
    out += ']';
  } else {
    out += '{';
    for (auto& [key, item] : v->properties) {
      if (out.back() != '{') out += ',';
      quote(out, key);
      out += ':';
      encode(out, item);
    }
    out += '}';
  }
}

static GLint integer(GLenum key) {
  GLint value = 0;
  glGetIntegerv(key, &value);
  return value;
}

static void discard(bool es3) {
  GLenum target = es3 ? GL_DRAW_FRAMEBUFFER : GL_FRAMEBUFFER;
  GLint draw = integer(GL_FRAMEBUFFER_BINDING);
  glBindFramebuffer(target, 0);
  GLint output = es3 ? integer(GL_DRAW_BUFFER0) : GL_BACK;
  GLenum back = GL_BACK;
  if (output == GL_NONE) glDrawBuffers(1, &back);
  GLboolean scissor = glIsEnabled(GL_SCISSOR_TEST);
  GLboolean rasterizer = es3 && glIsEnabled(GL_RASTERIZER_DISCARD);
  GLboolean colorMask[4], depthMask;
  GLfloat color[4], depth;
  glGetBooleanv(GL_COLOR_WRITEMASK, colorMask);
  glGetBooleanv(GL_DEPTH_WRITEMASK, &depthMask);
  glGetFloatv(GL_COLOR_CLEAR_VALUE, color);
  glGetFloatv(GL_DEPTH_CLEAR_VALUE, &depth);
  GLint stencil = integer(GL_STENCIL_CLEAR_VALUE);
  GLint frontMask = integer(GL_STENCIL_WRITEMASK);
  GLint backMask = integer(GL_STENCIL_BACK_WRITEMASK);
  if (scissor) glDisable(GL_SCISSOR_TEST);
  if (rasterizer) glDisable(GL_RASTERIZER_DISCARD);
  glColorMask(true, true, true, true);
  glDepthMask(true);
  glStencilMask(~0u);
  glClearColor(0, 0, 0, 0);
  glClearDepthf(1);
  glClearStencil(0);
  glClear(GL_COLOR_BUFFER_BIT | GL_DEPTH_BUFFER_BIT | GL_STENCIL_BUFFER_BIT);
  glClearColor(color[0], color[1], color[2], color[3]);
  glClearDepthf(depth);
  glClearStencil(stencil);
  glColorMask(colorMask[0], colorMask[1], colorMask[2], colorMask[3]);
  glDepthMask(depthMask);
  glStencilMaskSeparate(GL_FRONT, frontMask);
  glStencilMaskSeparate(GL_BACK, backMask);
  if (scissor) glEnable(GL_SCISSOR_TEST);
  if (rasterizer) glEnable(GL_RASTERIZER_DISCARD);
  if (output == GL_NONE) {
    GLenum none = GL_NONE;
    glDrawBuffers(1, &none);
  }
  glBindFramebuffer(target, draw);
}

static const char* capture(napi_env env, unsigned char* bytes, size_t len, bool present) {
  if (present && !env->dirty) return "false";
  auto context = static_cast<WebGLRenderingContext*>(env->receiver.data);
  if (!context || !context->EnsureNativeContextCurrent()) return nullptr;
  EGLint width = 0, height = 0;
  auto display = eglGetCurrentDisplay();
  auto surface = eglGetCurrentSurface(EGL_READ);
  if (!eglQuerySurface(display, surface, EGL_WIDTH, &width) ||
      !eglQuerySurface(display, surface, EGL_HEIGHT, &height) ||
      width < 1 || height < 1 || size_t(width) * height * 4 != len) return nullptr;
  GLenum target = env->es3 ? GL_READ_FRAMEBUFFER : GL_FRAMEBUFFER;
  GLint read = integer(env->es3 ? GL_READ_FRAMEBUFFER_BINDING : GL_FRAMEBUFFER_BINDING);
  glBindFramebuffer(target, 0);
  GLint alignment = integer(GL_PACK_ALIGNMENT);
  glPixelStorei(GL_PACK_ALIGNMENT, 1);
  GLint buffer = 0, mode = 0, pack[3];
  constexpr GLenum keys[] = {GL_PACK_ROW_LENGTH, GL_PACK_SKIP_PIXELS, GL_PACK_SKIP_ROWS};
  if (env->es3) {
    mode = integer(GL_READ_BUFFER);
    glReadBuffer(GL_BACK);
    buffer = integer(GL_PIXEL_PACK_BUFFER_BINDING);
    glBindBuffer(GL_PIXEL_PACK_BUFFER, 0);
    for (size_t i = 0; i < 3; ++i) {
      pack[i] = integer(keys[i]);
      glPixelStorei(keys[i], 0);
    }
  }
  glReadPixels(0, 0, width, height, GL_RGBA, GL_UNSIGNED_BYTE, bytes);
  if (env->es3) {
    for (size_t i = 0; i < 3; ++i) glPixelStorei(keys[i], pack[i]);
    glBindBuffer(GL_PIXEL_PACK_BUFFER, buffer);
    glReadBuffer(mode);
  }
  glPixelStorei(GL_PACK_ALIGNMENT, alignment);
  glBindFramebuffer(target, read);
  if (present) {
    env->dirty = false;
    if (!env->preserve) discard(env->es3);
  }
  const size_t stride = size_t(width) * 4;
  for (int y = 0; y < height / 2; ++y) {
    auto top = bytes + y * stride;
    std::swap_ranges(top, top + stride, bytes + len - (y + 1) * stride);
  }
  if (env->alpha && !env->premultiplied) {
    for (size_t i = 0; i < len; i += 4) {
      unsigned alpha = bytes[i + 3];
      for (size_t j = i; j < i + 3; ++j) bytes[j] = (bytes[j] * alpha + 127) / 255;
    }
  }
  return "true";
}

extern "C" napi_env webgl_open() noexcept {
  try {
    static const bool ready = [] {
      static napi_env__ setup;
      nodejsgl::EXTColorBufferFloatExtension::Register(&setup, nullptr);
      nodejsgl::EXTFloatBlendExtension::Register(&setup, nullptr);
      nodejsgl::OESTextureFloatLinearExtension::Register(&setup, nullptr);
      nodejsgl::OESStandardDerivativesExtension::Register(&setup, nullptr);
      nodejsgl::OESElementIndexUintExtension::Register(&setup, nullptr);
      return WebGLRenderingContext::Register(&setup, nullptr) == napi_ok;
    }();
    if (!ready) return nullptr;
    auto env = new napi_env__;
    env->receiver.type = napi_object;
    return env;
  } catch (...) {
    return nullptr;
  }
}

extern "C" void webgl_close(napi_env env) noexcept { delete env; }

extern "C" const char* webgl_call(napi_env env, const char* name, const double* args,
                                   size_t count, unsigned char* bytes, size_t len) noexcept {
  try {
    if (!strcmp(name, "present")) return capture(env, bytes, len, true);
    if (!strcmp(name, "copy")) return capture(env, bytes, len, false);
    const auto it = methods.find(name);
    if (it == methods.end() || count % 2 || count > 32) return nullptr;
    if ((it->first == "create") == bool(env->receiver.data)) return nullptr;
    env->values.clear();
    env->result.clear();
    env->failed = false;
    napi_callback_info__ info;
    info.args.reserve(count / 2);
    for (size_t i = 0; i < count; i += 2) {
      if (!(args[i] >= 0 && args[i] <= 16)) return nullptr;
      int kind = static_cast<int>(args[i]);
      double n = args[i + 1];
      napi_value v;
      if (kind <= napi_number) {
        v = env->make(static_cast<napi_valuetype>(kind), n);
      } else if (kind == napi_string) {
        napi_create_string_utf8(env, reinterpret_cast<char*>(bytes), len, &v);
      } else if (kind == 5) {
        if (!(n >= 1 && n < env->next_handle)) return nullptr;
        auto handle = env->handles.find(static_cast<uint64_t>(n));
        if (handle == env->handles.end()) return nullptr;
        v = &handle->second;
      } else if (kind == 6) {
        napi_create_array(env, &v);
        size_t start = 0;
        for (size_t j = 0; j < len; j++) {
          if (bytes[j]) continue;
          napi_value entry;
          napi_create_string_utf8(env, reinterpret_cast<char*>(bytes + start), j - start, &entry);
          v->elements.push_back(entry);
          start = j + 1;
        }
        if (start != len) return nullptr;
      } else if (kind >= 8 && kind <= 16) {
        constexpr size_t sizes[] = {1, 1, 1, 2, 2, 4, 4, 4, 8};
        v = env->make(napi_object);
        v->typed = kind - 8;
        v->data = bytes;
        v->length = len / sizes[v->typed];
      } else {
        return nullptr;
      }
      info.args.push_back(v);
    }
    napi_value value = it->second(env, &info);
    if (env->failed) return nullptr;
    if (value == &env->receiver && count == 12) {
      uint32_t flags;
      napi_get_value_uint32(env, info.args[5], &flags);
      env->es3 = args[5] == 3;
      env->alpha = integer(GL_ALPHA_BITS) > 0;
      env->premultiplied = flags & 16;
      env->preserve = flags & 32;
      env->dirty = true;
      discard(env->es3);
      return "true";
    }
    const auto& method = it->first;
    if (method == "deleteSync" && count == 2 && args[0] == 5) {
      auto sync = info.args[0];
      sync->finalize(env, sync->data, nullptr);
      env->handles.erase(static_cast<uint64_t>(args[1]));
    }
    if (method == "drawingBufferStorage") {
      discard(env->es3);
      env->dirty = true;
    } else if (!env->dirty && (method == "clear" || method.find("clearBuffer") == 0 ||
               method == "blitFramebuffer" || (method.find("draw") == 0 && method != "drawBuffers"))) {
      env->dirty = !integer(GL_FRAMEBUFFER_BINDING);
    }
    if (!value) return "";
    if (value->finalize) {
      auto id = env->next_handle++;
      try {
        env->handles.emplace(id, std::move(*value));
      } catch (...) {
        value->finalize(env, value->data, nullptr);
        throw;
      }
      env->result = std::to_string(id);
    } else {
      encode(env->result, value);
    }
    return env->result.c_str();
  } catch (const std::bad_alloc&) {
    return "oom";
  } catch (...) {
    return nullptr;
  }
}
