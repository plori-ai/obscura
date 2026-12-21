// Install the single-document API surface before the snapshot is sealed.
// Resource loaders, persistence and transport ops are absent in this build.
{
  for (const name of [
    'XMLHttpRequest', 'XMLHttpRequestEventTarget', 'XMLHttpRequestUpload',
    'EventSource', 'WebSocket', 'WebTransport', 'BroadcastChannel',
    'MessageChannel', 'MessagePort', 'postMessage', 'Worker', 'SharedWorker',
    'ServiceWorker', 'ServiceWorkerContainer', 'ServiceWorkerRegistration',
    'RTCPeerConnection', 'RTCDataChannel', 'RTCPeerConnectionIceEvent',
    'RTCSessionDescription', 'RTCIceCandidate', 'MediaStream', 'MediaStreamTrack',
    'Audio', 'AudioContext', 'OfflineAudioContext', 'webkitAudioContext',
    'speechSynthesis', 'SpeechSynthesisUtterance', 'WebGLRenderingContext',
    'WebGL2RenderingContext', 'Notification', 'Storage', 'StorageEvent',
    'indexedDB', 'caches', 'cookieStore',
  ]) delete globalThis[name];
  for (const name of [
    'serviceWorker', 'mediaDevices', 'clipboard', 'permissions', 'geolocation',
    'storage', 'connection', 'gpu',
  ]) delete navigator[name];

  globalThis.fetch = async function fetch() { throw new TypeError('Failed to fetch'); };
  navigator.sendBeacon = function sendBeacon() { return false; };
  navigator.cookieEnabled = false;

  function denyStorage() {
    throw new DOMException('Storage is unavailable in this document.', 'SecurityError');
  }
  for (const name of ['localStorage', 'sessionStorage']) {
    Object.defineProperty(globalThis, name, {
      configurable: true, enumerable: true, get: denyStorage,
    });
  }
  Object.defineProperty(Document.prototype, 'cookie', {
    configurable: true, enumerable: true, get() { return ''; }, set: denyStorage,
  });
}

// The host supplies a native hit-test result. Keep the constructors and
// dispatch path captured before the first document script runs.
{
  const Wheel = WheelEvent, Scroll = Event, later = setTimeout;
  const dispatch = (target, event) =>
    _host.__obscura_dispatchDomEvent(target, _host.__obscura_markTrusted(event));
  _host.wheel = (id, x, y, deltaX, deltaY, modifiers) =>
    dispatch(_wrapEl(id) || document.body || document, new Wheel('wheel', {
      bubbles: true, cancelable: true, composed: true, view: globalThis,
      clientX: x, clientY: y, deltaX, deltaY, deltaMode: 0,
      altKey: !!(modifiers & 1), ctrlKey: !!(modifiers & 2),
      metaKey: !!(modifiers & 4), shiftKey: !!(modifiers & 8)
    }));
  _host.wheelScrolled = ids => {
    _host.__obscura_recompute_intersections?.();
    later(() => {
      for (const id of ids) {
        if (id === null) {
          dispatch(document, new Scroll('scroll'));
          dispatch(globalThis, new Scroll('scroll'));
        } else {
          dispatch(_wrapEl(id), new Scroll('scroll'));
        }
      }
    }, 0);
  };
}
