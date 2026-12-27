import { LINKS, RELEASE } from '../data.ts';
import { DownloadIcon } from './Icons.tsx';

export function FinalCtaFooter() {
  return (
    <div className="closing-band grain-surface">
      <div className="container">
        <section className="cta-center reveal" aria-labelledby="cta-title">
          <h2 id="cta-title" className="cta-title">
            Ready to browse your gallery?
          </h2>
          <p className="cta-subtitle">
            Download the portable Windows x64 executable ({RELEASE.version}, {RELEASE.size}) and
            verify its checksum against{' '}
            <a
              href={LINKS.checksums}
              download="SHA256SUMS.txt"
              className="inline-link inline-link-light"
            >
              SHA256SUMS.txt
            </a>
            .
          </p>
          <div className="cta-actions">
            <a
              href={LINKS.downloadExe}
              download={RELEASE.filename}
              className="btn btn-cream btn-lg"
            >
              <DownloadIcon />
              <span>Download for Windows</span>
            </a>
            <a
              href={LINKS.repo}
              target="_blank"
              rel="noreferrer"
              className="btn btn-ghost-light btn-lg"
            >
              View on GitHub
            </a>
          </div>
        </section>

        <footer className="site-footer">
          <div className="footer-left">
            <a href="#overview" className="brand">
              <img
                src="./assets/icon.png"
                alt=""
                width={26}
                height={26}
                className="brand-icon"
              />
              <span>RustyPhotos</span>
            </a>
            <p className="footer-copy">
              Open-source under the MIT License · Created by Ghanendra Chakradhari
            </p>
          </div>

          <nav className="footer-links" aria-label="Documentation and repository">
            <a href={LINKS.repo} target="_blank" rel="noreferrer">
              GitHub
            </a>
            <a href={LINKS.releases} target="_blank" rel="noreferrer">
              Releases
            </a>
            <a href={LINKS.deviceNotes} target="_blank" rel="noreferrer">
              Device Notes
            </a>
            <a href={LINKS.architecture} target="_blank" rel="noreferrer">
              Architecture
            </a>
            <a href={LINKS.privacy} target="_blank" rel="noreferrer">
              Privacy
            </a>
            <a href={LINKS.codeSigning} target="_blank" rel="noreferrer">
              Code Signing
            </a>
            <a href={LINKS.license} target="_blank" rel="noreferrer">
              MIT License
            </a>
          </nav>
        </footer>
      </div>
    </div>
  );
}
