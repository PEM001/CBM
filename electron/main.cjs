const { app, BrowserWindow, dialog, ipcMain } = require('electron');
const path = require('node:path');
const fs = require('node:fs');
const { execFile, spawn } = require('node:child_process');
const { promisify } = require('node:util');
const execFileAsync = promisify(execFile);

let mainWindow;
let activeEngineChild = null;
function createWindow() {
  mainWindow = new BrowserWindow({
    width: 1440,
    height: 920,
    minWidth: 1100,
    minHeight: 720,
    backgroundColor: '#f6f8fb',
    title: 'Caesium Bulk Manager',
    autoHideMenuBar: true,
    webPreferences: {
      preload: path.join(__dirname, 'preload.cjs'),
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: true
    }
  });

  const isDevelopment = process.argv.includes('--dev');
  if (isDevelopment) {
    mainWindow.loadURL('http://127.0.0.1:5173/');
  } else {
    mainWindow.loadFile(path.join(__dirname, '..', 'dist', 'index.html'));
  }
}

app.whenReady().then(() => {
  ipcMain.handle('dialog:select-folder', async (_event, defaultPath) => {
    const result = await dialog.showOpenDialog(mainWindow, {
      title: 'انتخاب پوشه تصاویر',
      defaultPath: typeof defaultPath === 'string' ? defaultPath : undefined,
      properties: ['openDirectory', 'createDirectory']
    });
    return result.canceled ? null : result.filePaths[0];
  });
  ipcMain.handle('app:version', () => app.getVersion());
  ipcMain.handle('engine:status', () => {
    const executable = path.join(__dirname, '..', 'engine', 'target', 'release', 'caesium-bulk-engine.exe');
    const exists = fs.existsSync(executable);
    return { connected: exists, executable, message: exists ? 'موتور Rust آماده است.' : 'ابتدا موتور Rust را با cargo build --release بسازید.' };
  });
  ipcMain.handle('engine:command', (_event, command) => {
    if (!['pause', 'resume', 'stop'].includes(command)) throw new Error('فرمان موتور معتبر نیست.');
    if (!activeEngineChild || activeEngineChild.killed || !activeEngineChild.stdin.writable) {
      throw new Error('پردازشی برای کنترل وجود ندارد.');
    }
    activeEngineChild.stdin.write(command + '\n');
    return { ok: true, command };
  });
  ipcMain.handle('engine:scan', async (_event, rootFolder) => {
    if (typeof rootFolder !== 'string' || !rootFolder.trim()) throw new Error('پوشه ورودی معتبر نیست.');
    const executable = path.join(__dirname, '..', 'engine', 'target', 'release', 'caesium-bulk-engine.exe');
    if (!fs.existsSync(executable)) throw new Error('فایل اجرایی موتور پیدا نشد. ابتدا cargo build --release را در پوشه engine اجرا کنید.');
    const databasePath = path.join(app.getPath('userData'), 'caesium-bulk-manager.sqlite3');
    const { stdout } = await execFileAsync(executable, ['scan', databasePath, rootFolder], { windowsHide: true, maxBuffer: 1024 * 1024 });
    const result = JSON.parse(stdout.trim());
    if (!result.ok) throw new Error(result.error || 'اسکن ناموفق بود.');
    return result;
  });
  ipcMain.handle('engine:process', async (_event, jobId, settings) => {
    if (!Number.isInteger(jobId) || !settings || typeof settings !== 'object') throw new Error('اطلاعات پردازش معتبر نیست.');
    const executable = path.join(__dirname, '..', 'engine', 'target', 'release', 'caesium-bulk-engine.exe');
    if (!fs.existsSync(executable)) throw new Error('فایل اجرایی موتور پیدا نشد. ابتدا cargo build --release را در پوشه engine اجرا کنید.');
    const databasePath = path.join(app.getPath('userData'), 'caesium-bulk-manager.sqlite3');
    const args = [
      'process', databasePath, String(jobId), settings.rootFolder, settings.outputMode,
      settings.outputFolder || '', settings.suffix || '_compressed', String(settings.quality),
      settings.outputFormat, String(Boolean(settings.keepMetadata)), String(Boolean(settings.skipIfLarger)),
      settings.resizeMode, String(settings.width || 1920), String(settings.heightOrPercentage || 1080),
      String(Boolean(settings.preventEnlargement)), String(Boolean(settings.keepAspect)),
      settings.duplicatePolicy, String(settings.concurrency || 1),
      settings.jpegChromaSubsampling || 'auto', String(Boolean(settings.jpegProgressive)),
      String(Boolean(settings.jpegPreserveIcc)), String(settings.pngQuality ?? 30),
      String(settings.pngOptimizationLevel ?? 6), String(settings.webpQuality ?? 60)
    ];
    if (activeEngineChild) throw new Error('یک پردازش در حال اجراست.');
    return await new Promise((resolve, reject) => {
      const child = spawn(executable, args, { windowsHide: true, stdio: ['pipe', 'pipe', 'pipe'] });
      activeEngineChild = child;
      let stdoutBuffer = '';
      let stderr = '';
      let engineError = '';
      let terminalEvent = null;
      child.stdout.setEncoding('utf8');
      child.stderr.setEncoding('utf8');
      child.stdout.on('data', chunk => {
        stdoutBuffer += chunk;
        const lines = stdoutBuffer.split(/\r?\n/);
        stdoutBuffer = lines.pop() || '';
        for (const line of lines) {
          if (!line.trim()) continue;
          try {
            const event = JSON.parse(line);
            if (event.event === 'error') engineError = event.message || 'خطای موتور فشرده‌سازی';
            if (event.event === 'completed' || event.event === 'stopped') terminalEvent = event.event;
            if (event.event === 'completed' || event.event === 'stopped') terminalEvent = event.event;
            mainWindow?.webContents.send('engine:event', event);
          } catch { /* ignore non-JSON diagnostic lines */ }
        }
      });
      child.stderr.on('data', chunk => { stderr += chunk; });
      child.on('error', error => { if (activeEngineChild === child) activeEngineChild = null; reject(error); });
      child.on('close', code => {
        if (activeEngineChild === child) activeEngineChild = null;
        if (stdoutBuffer.trim()) {
          try {
            const event = JSON.parse(stdoutBuffer);
            if (event.event === 'error') engineError = event.message || 'خطای موتور فشرده‌سازی';
            mainWindow?.webContents.send('engine:event', event);
          } catch {}
        }
        if (code === 0) resolve({ ok: true, outcome: terminalEvent });
        else reject(new Error(engineError || stderr.trim() || `موتور با کد ${code} متوقف شد.`));
      });
    });
  });
  createWindow();
  app.on('activate', () => {
    if (BrowserWindow.getAllWindows().length === 0) createWindow();
  });
});

app.on('window-all-closed', () => {
  if (process.platform !== 'darwin') app.quit();
});
