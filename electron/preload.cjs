const { contextBridge, ipcRenderer } = require('electron');
contextBridge.exposeInMainWorld('caesiumApp', {
  selectFolder: (defaultPath) => ipcRenderer.invoke('dialog:select-folder', defaultPath),
  getVersion: () => ipcRenderer.invoke('app:version'),
  getEngineStatus: () => ipcRenderer.invoke('engine:status'),
  scanFolder: (rootFolder) => ipcRenderer.invoke('engine:scan', rootFolder),
  processJob: (jobId, settings) => ipcRenderer.invoke('engine:process', jobId, settings),\n  sendEngineCommand: (command) => ipcRenderer.invoke('engine:command', command),
  onEngineEvent: (callback) => {
    const listener = (_event, payload) => callback(payload);
    ipcRenderer.on('engine:event', listener);
    return () => ipcRenderer.removeListener('engine:event', listener);
  }
});
