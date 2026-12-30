import { useEffect, useState } from 'react';
import { findUpdate, installUpdate, updatePlatform, RELEASE_PAGE, type AppUpdate } from '../utils/appUpdate';

/** "Update available": asks GitHub once per start. "Later" waits for the next one. */
export function UpdatePrompt() {
  const [update, setUpdate] = useState<AppUpdate | null>(null);
  const [busy, setBusy] = useState(false);
  const [percent, setPercent] = useState(0);
  const [problem, setProblem] = useState('');

  useEffect(() => {
    let alive = true;
    void findUpdate().then(found => {
      if (alive) setUpdate(found);
    });
    return () => {
      alive = false;
    };
  }, []);

  if (!update) return null;
  const platform = updatePlatform();

  const start = async () => {
    setBusy(true);
    setProblem('');
    setPercent(0);
    try {
      await installUpdate(update, setPercent);
      // Android: the installer is open now; iPhone: the release page is.
      if (platform !== 'windows') setUpdate(null);
    } catch (e) {
      setProblem(String((e as Error)?.message || e));
    } finally {
      setBusy(false);
    }
  };

  const note = problem
    ? problem
    : busy
      ? platform === 'windows'
        ? 'Downloading... the app restarts when it is done.'
        : `Downloading... ${percent}%`
      : platform === 'ios'
        ? `You have ${__APP_VERSION__}. On iPhone, download the new IPA and install it the same way as before.`
        : `You have ${__APP_VERSION__}. Your library and settings are kept.`;

  return (
    <div className="fixed inset-0 z-[200] flex items-center justify-center bg-black/60 p-6" role="dialog" aria-label="Update available">
      <div className="w-full max-w-sm rounded-2xl bg-app-card border border-white/10 p-5 shadow-2xl">
        <p className="text-lg font-bold text-app-primary">Update available</p>
        <p className="text-sm text-app-secondary mt-0.5">FRF Music {update.version}</p>
        <p className="text-sm text-app-secondary mt-3">{note}</p>
        {busy ? (
          platform === 'android' && (
            <div className="mt-4 h-2 rounded-full bg-app-surface overflow-hidden">
              <div className="h-full bg-app-highlight transition-all" style={{ width: `${percent}%` }} />
            </div>
          )
        ) : (
          <div className="mt-4 flex flex-wrap gap-2">
            <button onClick={start} className="px-4 py-2 rounded-full bg-app-highlight text-app-inverse text-sm font-semibold">
              {problem ? 'Try again' : platform === 'ios' ? 'Open download page' : 'Update now'}
            </button>
            {problem && (
              <button onClick={() => window.open(RELEASE_PAGE, '_blank')} className="px-4 py-2 rounded-full bg-app-surface text-app-primary text-sm font-semibold">
                Downloads page
              </button>
            )}
            <button onClick={() => setUpdate(null)} className="px-4 py-2 rounded-full bg-app-surface text-app-primary text-sm font-semibold">
              Later
            </button>
          </div>
        )}
      </div>
    </div>
  );
}
