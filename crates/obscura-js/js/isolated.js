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
