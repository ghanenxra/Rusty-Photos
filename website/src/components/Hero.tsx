import { LINKS, RELEASE } from '../data.ts';
import { DownloadIcon } from './Icons.tsx';

export function Hero() {
  return (
    <section id="overview" className="hero">
      <div className="hero-grain" aria-hidden="true" />

      <div className="container">
        <div className="hero-content">
          <div className="hero-eyebrow">
            <span className="hero-eyebrow-dot" aria-hidden="true" />
            <span>Native Windows photo gallery</span>
          </div>

          <h1 className="hero-title">
            Your phone gallery,
            <br />
            right on your PC.
          </h1>

          <p className="hero-subtitle">
            Browse, organize and back up photos from your Android or iPhone with a
            lightweight native Windows app.
          </p>

          <div className="hero-ctas">
            <a
              href={LINKS.downloadExe}
              download={RELEASE.filename}
              className="btn btn-cream btn-lg"
            >
              <DownloadIcon />
              <span>Download for Windows</span>
            </a>
            <a href="#features" className="btn btn-ghost-light btn-lg">
              Explore features
            </a>
          </div>
        </div>

        <figure className="hero-window-wrap">
          <div className="app-window">
            <img
              src="./assets/gallery-dark.webp"
              alt="RustyPhotos desktop gallery showing date-grouped thumbnails, folders sidebar, search bar, and connected phone status in dark mode"
              width={1264}
              height={791}
              fetchPriority="high"
            />
          </div>
          <figcaption className="window-caption">
            RustyPhotos desktop interface (dark theme) running with the built-in demo library.
          </figcaption>
        </figure>
      </div>
    </section>
  );
}
