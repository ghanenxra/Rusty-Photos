import { useState } from 'react';
import { FAQ_ITEMS } from '../data.ts';
import { PlusIcon } from './Icons.tsx';

export function FaqSection() {
  const [openId, setOpenId] = useState<string>(FAQ_ITEMS[0].id);

  return (
    <section id="faq" className="section-sand" aria-labelledby="faq-title">
      <div className="container">
        <div className="section-header reveal">
          <h2 id="faq-title" className="section-title">
            Frequently asked questions.
          </h2>
          <p className="section-copy">
            Details drawn directly from the RustyPhotos documentation.
          </p>
        </div>

        <div className="faq-list reveal">
          {FAQ_ITEMS.map((item) => {
            const isOpen = openId === item.id;
            const buttonId = `faq-btn-${item.id}`;
            const panelId = `faq-panel-${item.id}`;

            return (
              <div key={item.id} className={`faq-item${isOpen ? ' is-open' : ''}`}>
                <button
                  id={buttonId}
                  type="button"
                  className="faq-trigger"
                  aria-expanded={isOpen}
                  aria-controls={panelId}
                  onClick={() => setOpenId(isOpen ? '' : item.id)}
                >
                  <span>{item.question}</span>
                  <span className="faq-icon" aria-hidden="true">
                    <PlusIcon />
                  </span>
                </button>

                <div
                  id={panelId}
                  role="region"
                  aria-labelledby={buttonId}
                  className="faq-panel"
                >
                  <div className="faq-panel-inner">
                    <p className="faq-answer">
                      {item.answer}
                      {item.link && (
                        <>
                          <br />
                          <a
                            href={item.link.href}
                            target="_blank"
                            rel="noreferrer"
                            className="inline-link faq-answer-link"
                          >
                            {item.link.label}
                          </a>
                        </>
                      )}
                    </p>
                  </div>
                </div>
              </div>
            );
          })}
        </div>
      </div>
    </section>
  );
}
