import { LINKS, STEPS } from '../data.ts';

export function HowItWorks() {
  return (
    <section className="section-sand" aria-labelledby="steps-title">
      <div className="container">
        <div className="section-header reveal">
          <h2 id="steps-title" className="section-title">
            Plug in, browse, save.
          </h2>
          <p className="section-copy">
            No cloud uploads, no companion app required on your phone, and no setup wizard.
          </p>
        </div>

        <div className="steps-grid">
          {STEPS.map((step, index) => (
            <article
              key={step.number}
              className="step-card reveal"
              style={{ transitionDelay: `${index * 60}ms` }}
            >
              <span className="step-number">{step.number}.</span>
              <h3 className="step-title">{step.title}</h3>
              <p className="step-desc">{step.description}</p>
            </article>
          ))}
        </div>

        <div className="steps-footnote reveal">
          <p>
            Keep your phone unlocked while connecting. Android phones may need{' '}
            <strong>File transfer</strong> mode enabled; iPhones require{' '}
            <strong>Apple Devices</strong> or <strong>iTunes</strong> and tapping{' '}
            <strong>Trust This Computer</strong>.
          </p>
          <a
            href={LINKS.deviceNotes}
            target="_blank"
            rel="noreferrer"
            className="inline-link"
          >
            Device setup notes
          </a>
        </div>
      </div>
    </section>
  );
}
