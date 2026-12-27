import { LINKS, PRIVACY_PILLARS } from '../data.ts';

export function PrivacySection() {
  return (
    <section
      className="privacy-section grain-surface"
      aria-labelledby="privacy-title"
    >
      <div className="container">
        <div className="privacy-lead reveal">
          <h2 id="privacy-title" className="privacy-title">
            Private by default.
            <br />
            Native by design.
          </h2>
          <p className="privacy-copy">
            RustyPhotos keeps your photos between your phone and your PC. Browsing and backups
            run read-only against the connected device, with local caching stored right on your
            computer.
          </p>
        </div>

        <div className="privacy-grid">
          {PRIVACY_PILLARS.map((pillar, index) => (
            <article
              key={pillar.title}
              className="reveal"
              style={{ transitionDelay: `${index * 60}ms` }}
            >
              <h3 className="privacy-pillar-title">{pillar.title}</h3>
              <p className="privacy-pillar-desc">{pillar.description}</p>
            </article>
          ))}
        </div>

        <p className="privacy-footer-link reveal">
          <a
            href={LINKS.privacy}
            target="_blank"
            rel="noreferrer"
            className="inline-link inline-link-light"
          >
            Read the full privacy policy
          </a>
        </p>
      </div>
    </section>
  );
}
