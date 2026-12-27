import { useState } from 'react';
import { MoonIcon, SunIcon } from './Icons.tsx';

type GalleryTheme = 'light' | 'dark';

export function ProductPreview() {
  const [theme, setTheme] = useState<GalleryTheme>('light');

  return (
    <section id="gallery" className="preview-section" aria-labelledby="gallery-title">
      <div className="container reveal">
        <div className="preview-topbar">
          <div className="preview-heading">
            <h2 id="gallery-title" className="section-title">
              Built to feel calm in either theme.
            </h2>
            <p className="section-copy">
              Compare the actual dark charcoal and warm beige light themes directly from the
              Windows app.
            </p>
          </div>

          <div className="theme-switch" role="group" aria-label="Gallery preview theme">
            <button
              type="button"
              className={`theme-switch-btn${theme === 'light' ? ' is-active' : ''}`}
              aria-pressed={theme === 'light'}
              onClick={() => setTheme('light')}
            >
              <SunIcon />
              <span>Light</span>
            </button>
            <button
              type="button"
              className={`theme-switch-btn${theme === 'dark' ? ' is-active' : ''}`}
              aria-pressed={theme === 'dark'}
              onClick={() => setTheme('dark')}
            >
              <MoonIcon />
              <span>Dark</span>
            </button>
          </div>
        </div>

        <figure style={{ margin: 0 }}>
          <div className="preview-stage">
            <img
              src="./assets/gallery-light.webp"
              alt="RustyPhotos gallery in warm beige light mode showing All Photos, folder sidebar, search, date filter, thumbnail slider, and date-grouped media"
              width={1264}
              height={791}
              className={`preview-img${theme === 'light' ? ' is-visible' : ''}`}
              loading="lazy"
            />
            <img
              src="./assets/gallery-dark.webp"
              alt="RustyPhotos gallery in charcoal dark mode showing All Photos, folder sidebar, search, date filter, thumbnail slider, and date-grouped media"
              width={1264}
              height={791}
              className={`preview-img${theme === 'dark' ? ' is-visible' : ''}`}
              loading="lazy"
            />
          </div>

          <figcaption className="preview-meta">
            <p className="preview-note">
              Date-grouped timeline with sidebar folders, media type filter, search, sort toggle,
              thumbnail size slider, and live USB connection status.
            </p>
            <span>Shown with the built-in demo library</span>
          </figcaption>
        </figure>
      </div>
    </section>
  );
}
