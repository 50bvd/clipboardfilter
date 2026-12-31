// Gives the interface the same `window.api` as the preload script of the 1.x
// versions. Runs before the scripts of the page.
(() => {
  const tauri = window.__TAURI_INTERNALS__;
  const listen = (event, callback) => tauri.invoke('plugin:event|listen', {
    event, target: { kind: 'Any' }, handler: tauri.transformCallback((message) => callback(message.payload))
  });
  Object.defineProperty(window, 'api', {
    value: Object.freeze({
      async invoke(channel, ...args) {
        try {
          return await tauri.invoke('ipc', { channel, args });
        } catch (code) {
          throw new Error(typeof code === 'string' ? code : 'unknown');
        }
      },
      onSettingsChanged: (callback) => listen('settings-changed', callback),
      onUpdateStatus: (callback) => listen('update-status', callback),
      onUpdateDownload: (callback) => listen('update-download', callback)
    })
  });
})();
