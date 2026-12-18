import React, { useEffect, useMemo, useState } from 'react';
import {
  Aperture, FolderOpen, Images, Settings2, SlidersHorizontal, FileWarning,
  LayoutDashboard, Play, Pause, Square, ChevronLeft, ShieldCheck, HardDrive,
  RefreshCw, Eye, Gauge, Info, CheckCircle2, LockKeyhole, MonitorDown
} from 'lucide-react';

const initialSettings = {
  quality: 80, outputMode: 'beside', replaceStrategy: 'immediate', duplicatePolicy: 'skip',
  suffix: '_compressed', outputFormat: 'original', keepMetadata: false,
  jpegChromaSubsampling: 'auto', jpegProgressive: true, jpegPreserveIcc: false,
  pngQuality: 30, pngOptimizationLevel: 6, webpQuality: 60,
  skipIfLarger: true, concurrency: 1, resizeMode: 'percentage', width: 1920,
  height: 1080, percentage: 100, preventEnlargement: true, keepAspect: false
};

function Field({ label, children, hint }) {
  return <div className="field"><label>{label}</label>{children}{hint && <small>{hint}</small>}</div>;
}
function Toggle({ checked, onChange, label, description }) {
  return <label className="toggle-row"><span><b>{label}</b>{description && <small>{description}</small>}</span><input type="checkbox" checked={checked} onChange={e => onChange(e.target.checked)} /><i /></label>;
}
function Stat({ label, value, icon: Icon, tone }) {
  return <div className="stat-card"><div className={`stat-icon ${tone}`}><Icon size={19}/></div><div><span>{label}</span><strong>{value}</strong></div></div>;
}

export default function App() {
  const [folder, setFolder] = useState('');
  const [outputFolder, setOutputFolder] = useState('');
  const [settings, setSettings] = useState(() => {
    try {
      const saved = window.localStorage.getItem('cbm-settings-v1');
      return saved ? { ...initialSettings, ...JSON.parse(saved) } : initialSettings;
    } catch { return initialSettings; }
  });
  const [page, setPage] = useState('dashboard');
  const [engineStatus, setEngineStatus] = useState({ connected: false, message: 'اتصال رابط به موتور پردازش هنوز انجام نشده است.' });
  const [version, setVersion] = useState('0.1.0');
  const [displayPaused, setDisplayPaused] = useState({ progress: false, stats: false, activity: false });
  const [showStartOptions, setShowStartOptions] = useState(false);
  const [folderChoice, setFolderChoice] = useState('continue');
  const [notice, setNotice] = useState('');
  const [scanBusy, setScanBusy] = useState(false);
  const [scanSummary, setScanSummary] = useState(null);
  const [processing, setProcessing] = useState(false);
  const [enginePaused, setEnginePaused] = useState(false);
  const [processStats, setProcessStats] = useState(null);
  const [activityItems, setActivityItems] = useState([]);

  useEffect(() => {
    try { window.localStorage.setItem('cbm-settings-v1', JSON.stringify(settings)); } catch {}
  }, [settings]);

  useEffect(() => {
    window.caesiumApp?.getVersion?.().then(setVersion).catch(() => {});
    window.caesiumApp?.getEngineStatus?.().then(setEngineStatus).catch(() => {});
    const unsubscribe = window.caesiumApp?.onEngineEvent?.((event) => {
      if (event.event === 'stats') setProcessStats(event);
      if (['imageStarted', 'imageCompleted', 'imageSkipped', 'imageFailed'].includes(event.event)) {
        setActivityItems(items => [{ ...event, key: `${Date.now()}-${Math.random()}` }, ...items].slice(0, 100));
      }
      if (event.event === 'paused') setEnginePaused(true);
      if (event.event === 'completed' || event.event === 'stopped') { setProcessing(false); setEnginePaused(false); }
    });
    return () => unsubscribe?.();
  }, []);

  const update = (key, value) => setSettings(old => ({ ...old, [key]: value }));
  const sendEngineCommand = async (command) => {
    try { await window.caesiumApp?.sendEngineCommand?.(command); if (command === 'resume') setEnginePaused(false); }
    catch (error) { setNotice(error?.message || 'ارسال فرمان به موتور ناموفق بود.'); }
  };
  const chooseFolder = async (which) => {
    try {
      const selected = await window.caesiumApp?.selectFolder?.(which === 'output' ? outputFolder : folder);
      if (selected) which === 'output' ? setOutputFolder(selected) : setFolder(selected);
    } catch { setNotice('پنجره انتخاب پوشه باز نشد.'); }
  };
  const startClick = () => {
    if (!folder) { setNotice('ابتدا پوشه تصاویر را انتخاب کن.'); return; }
    setShowStartOptions(true);
  };
  const confirmStart = async () => {
    if (settings.outputMode === 'replace') { setNotice('جایگزینی فایل اصلی هنوز غیرفعال است؛ برای محافظت از اصل تصاویر، «کنار فایل اصلی» یا «پوشه خروجی جداگانه» را انتخاب کن.'); return; }
    if (settings.duplicatePolicy === 'replace') { setNotice('جایگزینی خروجی موجود هنوز فعال نیست؛ گزینه رد کردن فایل موجود را انتخاب کن.'); return; }
    if (settings.concurrency !== 1) { setNotice('در این نسخه پردازش ترتیبی است؛ تعداد پردازش هم‌زمان را روی ۱ قرار بده.'); return; }
    if (settings.outputMode === 'separate' && !outputFolder) { setNotice('ابتدا پوشه خروجی جداگانه را انتخاب کن.'); return; }

    setShowStartOptions(false);
    setScanBusy(true);
    setProcessing(false);
    setEnginePaused(false);
    setProcessStats(null);
    setActivityItems([]);
    setNotice('در حال اسکن و ثبت تصاویر در صف SQLite…');
    try {
      const result = await window.caesiumApp?.scanFolder?.(folder);
      if (!result) throw new Error('ارتباط با موتور برقرار نشد.');
      setScanSummary(result);
      setNotice(`اسکن ${result.total.toLocaleString('fa-IR')} تصویر کامل شد؛ فشرده‌سازی آغاز می‌شود…`);
      setProcessing(true);
      const payload = {
        rootFolder: folder,
        outputMode: settings.outputMode,
        outputFolder,
        suffix: settings.suffix,
        quality: settings.quality,
        outputFormat: settings.outputFormat,
        keepMetadata: settings.keepMetadata,
        jpegChromaSubsampling: settings.jpegChromaSubsampling,
        jpegProgressive: settings.jpegProgressive,
        jpegPreserveIcc: settings.jpegPreserveIcc,
        pngQuality: settings.pngQuality,
        pngOptimizationLevel: settings.pngOptimizationLevel,
        webpQuality: settings.webpQuality,
        skipIfLarger: settings.skipIfLarger,
        concurrency: settings.concurrency,
        resizeMode: settings.resizeMode,
        width: settings.width,
        heightOrPercentage: settings.resizeMode === 'percentage' ? settings.percentage : settings.height,
        preventEnlargement: settings.preventEnlargement,
        keepAspect: settings.keepAspect,
        duplicatePolicy: settings.duplicatePolicy
      };
      const processResult = await window.caesiumApp?.processJob?.(result.jobId, payload);
      setProcessing(false);
      setNotice(processResult?.outcome === 'stopped' ? 'پردازش پس از پایان امن تصویر جاری متوقف شد؛ موارد باقی‌مانده در صف پایگاه داده حفظ شده‌اند.' : 'فشرده‌سازی این دسته به پایان رسید. فایل‌های اصلی بدون جایگزینی باقی مانده‌اند.');
      const status = await window.caesiumApp?.getEngineStatus?.();
      if (status) setEngineStatus(status);
    } catch (error) {
      setProcessing(false);
      setNotice(error?.message || 'اجرای فشرده‌سازی ناموفق بود.');
    } finally {
      setScanBusy(false);
    }
  };
  const title = page === 'dashboard' ? 'داشبورد' : page === 'settings' ? 'تنظیمات فشرده‌سازی' : page === 'preview' ? 'پیش‌نمایش تصاویر' : 'گزارش تصاویر مشکل‌دار';

  return <div className="app-shell">
    <aside className="sidebar">
      <div className="brand"><div className="brand-mark"><Aperture size={24}/></div><div><b>Caesium</b><span>Bulk Manager</span></div></div>
      <div className="nav-caption">مدیریت</div>
      <button className={`nav-item ${page==='dashboard'?'active':''}`} onClick={()=>setPage('dashboard')}><LayoutDashboard size={18}/>داشبورد</button>
      <button className={`nav-item ${page==='settings'?'active':''}`} onClick={()=>setPage('settings')}><SlidersHorizontal size={18}/>تنظیمات فشرده‌سازی</button>
      <button className={`nav-item ${page==='preview'?'active':''}`} onClick={()=>setPage('preview')}><Eye size={18}/>پیش‌نمایش</button>
      <button className={`nav-item ${page==='problems'?'active':''}`} onClick={()=>setPage('problems')}><FileWarning size={18}/>گزارش تصاویر مشکل‌دار<span className="nav-count">۰</span></button>
      <div className="sidebar-bottom"><div className="safe-card"><ShieldCheck size={18}/><div><b>حالت ایمن</b><span>فایل اصلی بدون اجازه تغییر نمی‌کند.</span></div></div><div className="version">نسخه رابط {version}</div></div>
    </aside>

    <main className="main-area">
      <header className="topbar"><div><div className="breadcrumb">Caesium <ChevronLeft size={14}/><span>{title}</span></div><h1>{title}</h1></div><div className="top-actions"><span className={`engine-pill ${engineStatus.connected ? 'connected' : ''}`}><i/> {engineStatus.connected ? 'موتور Rust آماده است' : 'موتور پردازش آماده نیست'}</span><button className="icon-button" title="تنظیمات" onClick={()=>setPage('settings')}><Settings2 size={19}/></button></div></header>

      {page === 'dashboard' && <div className="content-grid">
        <section className="main-column">
          <div className="panel folder-panel"><div className="panel-heading"><div><h2>پوشه تصاویر</h2><p>پوشه اصلی را انتخاب کن؛ زیرپوشه‌ها نیز به‌صورت بازگشتی بررسی می‌شوند.</p></div><div className="panel-icon"><FolderOpen size={20}/></div></div>
            <div className="folder-picker"><div className="folder-path"><FolderOpen size={18}/><span>{folder || 'هنوز پوشه‌ای انتخاب نشده است'}</span></div><button className="button secondary" onClick={()=>chooseFolder('source')}>انتخاب پوشه</button></div>
            <div className="folder-foot"><span><Images size={15}/> پشتیبانی از پوشه‌های تو در تو</span><span><HardDrive size={15}/> ثبت صف در SQLite</span></div>
          </div>

          <div className="panel settings-panel"><div className="section-title"><div><h2>تنظیمات سریع</h2><p>پارامترهای اصلی فشرده‌سازی این دسته</p></div><button className="text-button" onClick={()=>setPage('settings')}>همه تنظیمات <ChevronLeft size={15}/></button></div>
            <div className="quality-box"><div className="quality-head"><div><b>کیفیت فشرده‌سازی</b><small>عدد بالاتر یعنی کیفیت بیشتر و فشرده‌سازی کمتر</small></div><div className="quality-value">{settings.quality}<small>/ ۱۰۰</small></div></div><input className="range" type="range" min="0" max="100" value={settings.quality} onChange={e=>update('quality',Number(e.target.value))}/><div className="range-labels"><span>حجم کمتر</span><span>کیفیت بیشتر</span></div></div>
            <div className="quick-options"><Field label="فرمت خروجی"><select value={settings.outputFormat} onChange={e=>update('outputFormat',e.target.value)}><option value="original">حفظ فرمت اصلی</option><option value="jpeg">JPEG</option><option value="png">PNG</option><option value="webp">WebP</option><option value="tiff">TIFF</option></select></Field><Field label="تعداد پردازش هم‌زمان"><select value={settings.concurrency} onChange={e=>update('concurrency',Number(e.target.value))}><option value="1">۱ (پیشنهادی)</option><option value="2">۲</option><option value="3">۳</option><option value="4">۴</option></select></Field></div>
          </div>

          <div className="panel output-panel"><div className="section-title"><div><h2>محل ذخیره خروجی</h2><p>نحوه ذخیره تصاویر فشرده‌شده را انتخاب کن.</p></div></div>
            <div className="inline-setting"><Field label="رفتار با فایل خروجی موجود"><select value={settings.duplicatePolicy} onChange={e=>update('duplicatePolicy',e.target.value)}><option value="skip">رد کردن فایل موجود (ایمن)</option><option value="replace">جایگزینی فایل موجود (فعلاً غیرفعال)</option></select></Field></div><div className="radio-cards">
              <label className={settings.outputMode==='beside'?'radio-card selected':''}><input type="radio" name="output" checked={settings.outputMode==='beside'} onChange={()=>update('outputMode','beside')}/><span className="radio-dot"/><div><b>کنار فایل اصلی</b><small>ذخیره در همان پوشه با پسوند دلخواه</small></div></label>
              <label className={settings.outputMode==='separate'?'radio-card selected':''}><input type="radio" name="output" checked={settings.outputMode==='separate'} onChange={()=>update('outputMode','separate')}/><span className="radio-dot"/><div><b>پوشه خروجی جداگانه</b><small>حفظ ساختار پوشه‌ها در مقصد</small></div></label>
              <label className={settings.outputMode==='replace'?'radio-card selected':''}><input type="radio" name="output" checked={settings.outputMode==='replace'} onChange={()=>update('outputMode','replace')}/><span className="radio-dot"/><div><b>جایگزینی فایل اصلی</b><small>با انتخاب روش جایگزینی</small></div></label>
            </div>
            {settings.outputMode==='beside' && <div className="inline-setting"><Field label="پسوند نام فایل"><input value={settings.suffix} onChange={e=>update('suffix',e.target.value)} /></Field></div>}
            {settings.outputMode==='separate' && <div className="folder-picker compact"><div className="folder-path"><FolderOpen size={17}/><span>{outputFolder || 'پوشه مقصد انتخاب نشده'}</span></div><button className="button secondary" onClick={()=>chooseFolder('output')}>انتخاب مقصد</button></div>}
            {settings.outputMode==='replace' && <div className="replace-options"><label className={settings.replaceStrategy==='immediate'?'choice selected':''}><input type="radio" name="replace" checked={settings.replaceStrategy==='immediate'} onChange={()=>update('replaceStrategy','immediate')}/><div><b>جایگزینی فوری</b><small>پس از فشرده‌سازی هر تصویر</small></div></label><label className={settings.replaceStrategy==='preview'?'choice selected':''}><input type="radio" name="replace" checked={settings.replaceStrategy==='preview'} onChange={()=>update('replaceStrategy','preview')}/><div><b>نگهداری برای پیش‌نمایش و تأیید نهایی</b><small>فایل اصلی تا تأیید نهایی دست‌نخورده می‌ماند.</small></div></label><div className="warning-note"><LockKeyhole size={16}/> عملیات جایگزینی تا تکمیل و آزمون مسیر بازیابی امن، غیرفعال است.</div></div>}
          </div>

          <div className="start-row"><div className="start-note"><ShieldCheck size={17}/><span>در این نسخه هیچ فایل اصلی به‌صورت خودکار حذف یا جایگزین نمی‌شود.</span></div><button className="button primary large" onClick={startClick} disabled={scanBusy}><Play size={17} fill="currentColor"/> {scanBusy ? (processing ? 'در حال فشرده‌سازی…' : 'در حال آماده‌سازی…') : 'شروع فشرده‌سازی'}</button></div>
        </section>

        <aside className="right-column"><div className="panel status-panel"><div className="section-title"><div><h2>وضعیت پردازش</h2><p>خلاصه وضعیت دسته فعلی</p></div><span className="status-badge idle">آماده‌به‌کار</span></div><div className="empty-progress"><div className="empty-ring"><Gauge size={28}/></div><b>{processing ? 'فشرده‌سازی در حال اجرا' : processStats?.total ? 'پردازش پایان یافته یا متوقف است' : 'هنوز پردازشی شروع نشده'}</b><span>{processing ? 'فشرده‌سازی تصاویر در حال انجام است.' : 'پس از شروع، پیشرفت اینجا نمایش داده می‌شود.'}</span></div>{processing && <div className="control-row"><button className="button secondary" onClick={()=>sendEngineCommand(enginePaused ? 'resume' : 'pause')}>{enginePaused ? <Play size={15}/> : <Pause size={15}/>} {enginePaused ? 'ادامه پردازش' : 'مکث امن'}</button><button className="button danger-outline" onClick={()=>sendEngineCommand('stop')}><Square size={14}/> توقف پس از پایان تصویر جاری</button></div>}<div className="progress-line"><span style={{width: processStats && processStats.total ? `${Math.round(processStats.processed / processStats.total * 100)}%` : '0%'}}/><b>{processStats && processStats.total ? `${Math.round(processStats.processed / processStats.total * 100)}٪` : '۰٪'}</b></div><div className="stat-grid"><Stat label="کل تصاویر" value={scanSummary ? scanSummary.total.toLocaleString('fa-IR') : '—'} icon={Images} tone="blue"/><Stat label="پردازش‌شده" value={processStats ? processStats.completed.toLocaleString('fa-IR') : '۰'} icon={CheckCircle2} tone="green"/><Stat label="باقی‌مانده" value={processStats ? processStats.remaining.toLocaleString('fa-IR') : (scanSummary ? scanSummary.total.toLocaleString('fa-IR') : '—')} icon={RefreshCw} tone="orange"/><Stat label="مشکل‌دار" value={(processStats ? processStats.failed + processStats.skipped : (scanSummary?.inaccessible || 0)).toLocaleString('fa-IR')} icon={FileWarning} tone="red"/></div></div>
          <div className="panel activity-panel"><div className="section-title"><div><h2>فعالیت‌های اخیر</h2><p>رویدادهای پردازش به‌ترتیب زمان</p></div><button className="pause-display" onClick={()=>setDisplayPaused(p=>({...p,activity:!p.activity}))}>{displayPaused.activity?<Play size={14}/>:<Pause size={14}/>} {displayPaused.activity?'ادامه نمایش':'توقف نمایش'}</button></div>{displayPaused.activity?<div className="paused-message">نمایش فعالیت‌ها متوقف است؛ فشرده‌سازی مستقل ادامه دارد.</div>:activityItems.length ? <div className="activity-empty">{activityItems.slice(0,8).map(item=><div key={item.key} className="activity-row"><div className="activity-dot"/><span>{item.event==='imageStarted'?'شروع':item.event==='imageCompleted'?'تکمیل':item.event==='imageSkipped'?'رد شد':'خطا'}: {item.fileName}</span></div>)}</div> : <div className="activity-empty"><div className="activity-dot"/><span>هنوز فعالیتی ثبت نشده است.</span></div>}</div>
          <div className="engine-card"><div className="engine-card-icon"><MonitorDown size={20}/></div><div><b>{engineStatus.connected ? 'موتور Rust شناسایی شد' : 'موتور Rust متصل نیست'}</b><span>{processing ? 'فشرده‌سازی در حال اجراست.' : scanSummary ? `آخرین دسته: ${scanSummary.total.toLocaleString('fa-IR')} تصویر · شناسه ${scanSummary.jobId}` : 'موتور Rust برای اسکن و فشرده‌سازی آماده است.'}</span></div></div>
        </aside>
      </div>}

      {page === 'settings' && <div className="page-content"><div className="panel"><div className="section-title"><div><h2>تنظیمات پیشرفته</h2><p>تنظیمات این صفحه هنگام شروع دسته به موتور Rust ارسال می‌شوند. در این نسخه فقط یک پردازشگر ترتیبی فعال است.</p></div></div><div className="settings-form-grid"><Field label="کیفیت (۰ تا ۱۰۰)"><div className="number-range"><input type="number" min="0" max="100" value={settings.quality} onChange={e=>update('quality',Math.max(0,Math.min(100,Number(e.target.value))))}/><input type="range" min="0" max="100" value={settings.quality} onChange={e=>update('quality',Number(e.target.value))}/></div></Field><Field label="فرمت خروجی"><select value={settings.outputFormat} onChange={e=>update('outputFormat',e.target.value)}><option value="original">حفظ فرمت اصلی</option><option value="jpeg">JPEG</option><option value="png">PNG</option><option value="webp">WebP</option><option value="tiff">TIFF</option></select></Field><Field label="تعداد پردازش هم‌زمان"><select value={settings.concurrency} onChange={e=>update('concurrency',Number(e.target.value))}><option value="1">۱</option><option value="2">۲</option><option value="3">۳</option><option value="4">۴</option></select></Field><Field label="حالت تغییر اندازه"><select value={settings.resizeMode} onChange={e=>update('resizeMode',e.target.value)}><option value="original">اندازه اصلی</option><option value="dimensions">ابعاد دلخواه</option><option value="percentage">درصد</option><option value="short">ضلع کوتاه</option><option value="long">ضلع بلند</option><option value="width">عرض</option><option value="height">ارتفاع</option></select></Field></div>
          {settings.resizeMode==='dimensions' && <div className="settings-form-grid two"><Field label="عرض (px)"><input type="number" min="1" value={settings.width} onChange={e=>update('width',Number(e.target.value))}/></Field><Field label="ارتفاع (px)"><input type="number" min="1" value={settings.height} onChange={e=>update('height',Number(e.target.value))}/></Field></div>}
          {settings.resizeMode==='percentage' && <Field label="درصد اندازه"><input type="number" min="1" value={settings.percentage} onChange={e=>update('percentage',Number(e.target.value))}/></Field>}
          <div className="settings-form-grid two">
            <Field label="JPEG Chroma Subsampling"><select value={settings.jpegChromaSubsampling} onChange={e=>update('jpegChromaSubsampling',e.target.value)}><option value="auto">Auto</option><option value="444">4:4:4</option><option value="422">4:2:2</option><option value="420">4:2:0</option><option value="411">4:1:1</option></select></Field>
            <Field label="کیفیت PNG (۰ تا ۱۰۰)"><input type="number" min="0" max="100" value={settings.pngQuality} onChange={e=>update('pngQuality',Math.max(0,Math.min(100,Number(e.target.value))))}/></Field>
            <Field label="سطح بهینه‌سازی PNG (۰ تا ۶)"><input type="number" min="0" max="6" value={settings.pngOptimizationLevel} onChange={e=>update('pngOptimizationLevel',Math.max(0,Math.min(6,Number(e.target.value))))}/></Field>
            <Field label="کیفیت WebP (۰ تا ۱۰۰)"><input type="number" min="0" max="100" value={settings.webpQuality} onChange={e=>update('webpQuality',Math.max(0,Math.min(100,Number(e.target.value))))}/></Field>
          </div>
          <div className="toggle-list"><Toggle checked={settings.keepMetadata} onChange={v=>update('keepMetadata',v)} label="حفظ اطلاعات متادیتا" description="اطلاعات EXIF و متادیتای پشتیبانی‌شده حفظ شود."/><Toggle checked={settings.jpegProgressive} onChange={v=>update('jpegProgressive',v)} label="Progressive JPEG" description="ذخیره JPEG به‌صورت progressive."/><Toggle checked={settings.jpegPreserveIcc} onChange={v=>update('jpegPreserveIcc',v)} label="حفظ پروفایل رنگ ICC"/><Toggle checked={settings.skipIfLarger} onChange={v=>update('skipIfLarger',v)} label="رد کردن خروجی بزرگ‌تر از فایل اصلی" description="اگر خروجی حجم بیشتری داشت، فایل اصلی بدون تغییر باقی بماند."/><Toggle checked={settings.preventEnlargement} onChange={v=>update('preventEnlargement',v)} label="جلوگیری از بزرگ‌نمایی"/><Toggle checked={settings.keepAspect} onChange={v=>update('keepAspect',v)} label="حفظ نسبت ابعاد"/></div>
          <div className="settings-actions"><button className="button secondary" onClick={()=>setSettings(initialSettings)}>بازنشانی تنظیمات</button><span className="muted-inline"><Info size={15}/> تنظیمات برای دسته جاری به موتور ارسال می‌شوند.</span></div></div>
        <div className="panel"><div className="section-title"><div><h2>پایگاه داده</h2><p>بازنشانی فقط رکوردهای SQLite را پاک می‌کند؛ فایل‌های تصاویر و خروجی‌ها حذف نمی‌شوند.</p></div></div><button className="button danger-outline" onClick={()=>setNotice('بازنشانی پایگاه داده تا زمان اتصال و کنترل وضعیت موتور غیرفعال است.')}>بازنشانی پایگاه داده</button></div></div>}

      {page==='preview' && <div className="page-content"><div className="panel empty-page"><div className="empty-ring"><Eye size={28}/></div><h2>پیش‌نمایش تصاویر</h2><p>پس از اتصال موتور و تولید خروجی‌ها، فهرست تصاویر فشرده‌شده و مقایسه قبل/بعد در این بخش نمایش داده می‌شود.</p><div className="preview-placeholder"><div><span>تصویر اصلی</span><Images size={30}/></div><div className="splitter-line"/><div><span>تصویر فشرده‌شده</span><Images size={30}/></div></div></div></div>}
      {page==='problems' && <div className="page-content"><div className="panel empty-page"><div className="empty-ring"><FileWarning size={28}/></div><h2>گزارش تصاویر مشکل‌دار</h2><p>خطاها، فرمت‌های پشتیبانی‌نشده و موارد ردشده پس از اتصال موتور در این صفحه ثبت می‌شوند.</p><div className="report-zero"><b>۰</b><span>مورد ثبت‌شده</span></div></div></div>}

      <footer className="footer"><span>Caesium Bulk Manager</span><span>موتور Rust · اسکن SQLite و فشرده‌سازی ترتیبی فعال</span></footer>
    </main>

    {showStartOptions && <div className="modal-backdrop"><div className="modal"><div className="modal-title"><div className="modal-icon"><Play size={20}/></div><div><h2>آماده‌سازی دسته جدید</h2><p>سیاست‌های این دسته را پیش از شروع انتخاب کن.</p></div></div><div className="modal-section"><b>رفتار با تصاویر موجود در سابقه</b><label className="modal-option"><input type="radio" name="folderchoice" value="continue" checked={folderChoice==='continue'} onChange={()=>setFolderChoice('continue')}/> ادامه موارد باقی‌مانده</label><label className="modal-option"><input type="radio" name="folderchoice" value="restart" checked={folderChoice==='restart'} onChange={()=>setFolderChoice('restart')}/> فشرده‌سازی از ابتدا</label></div><div className="modal-actions"><button className="button secondary" onClick={()=>setShowStartOptions(false)}>انصراف</button><button className="button primary" onClick={confirmStart}>تأیید تنظیمات</button></div></div></div>}
    {notice && <div className="toast"><Info size={17}/>{notice}<button onClick={()=>setNotice('')}>متوجه شدم</button></div>}
  </div>;
}
