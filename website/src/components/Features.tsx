import { FEATURES, type FeatureItem } from '../data.ts';
import { FeatureIcon } from './Icons.tsx';

function FeatureDetail({ type }: { type: FeatureItem['detailType'] }) {
  switch (type) {
    case 'views':
      return (
        <>
          <span className="mini-chip mini-chip-active">All</span>
          <span className="mini-chip">Photos</span>
          <span className="mini-chip">Videos</span>
        </>
      );
    case 'folders':
      return (
        <>
          <span className="mini-chip mini-chip-active">Camera</span>
          <span className="mini-chip">Screenshots</span>
          <span className="mini-chip">Favorites</span>
        </>
      );
    case 'conflicts':
      return (
        <>
          <span className="mini-chip">Rename</span>
          <span className="mini-chip">Skip</span>
          <span className="mini-chip">Overwrite</span>
        </>
      );
    case 'paths':
      return (
        <>
          <span className="mini-path">Camera/</span>
          <span className="mini-path">WhatsApp Images/</span>
        </>
      );
    case 'swatches':
      return (
        <div className="theme-swatch-row">
          <span className="swatch-pair">
            <span className="swatch-dot" style={{ backgroundColor: '#151517' }} />
            Dark
          </span>
          <span className="swatch-pair">
            <span className="swatch-dot" style={{ backgroundColor: '#F2EEE6' }} />
            Warm light
          </span>
        </div>
      );
    case 'keys':
      return (
        <>
          <span className="keycap">Del</span>
          <span>Stage locally</span>
          <span className="keycap">Ctrl+Z</span>
          <span>Undo</span>
        </>
      );
  }
}

export function Features() {
  return (
    <section
      id="features"
      className="section-sand features-section"
      aria-labelledby="features-title"
    >
      <div className="container">
        <div className="section-header reveal">
          <h2 id="features-title" className="section-title">
            Everything your gallery needs.
          </h2>
          <p className="section-copy">
            Focused tools for viewing, organizing, saving, and backing up your phone library
            over USB.
          </p>
        </div>

        <div className="features-grid">
          {FEATURES.map((feature, index) => (
            <article
              key={feature.id}
              className="feature-card reveal"
              style={{ transitionDelay: `${index * 24}ms` }}
            >
              <div className="feature-icon">
                <FeatureIcon name={feature.icon} />
              </div>
              <h3 className="feature-title">{feature.title}</h3>
              <p className="feature-desc">{feature.description}</p>
              <div className="feature-detail">
                <FeatureDetail type={feature.detailType} />
              </div>
            </article>
          ))}
        </div>
      </div>
    </section>
  );
}
