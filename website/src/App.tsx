import { useEffect, useState } from 'react';
import { NAV_ITEMS } from './data.ts';
import { Navbar } from './components/Navbar.tsx';
import { Hero } from './components/Hero.tsx';
import { ProductPreview } from './components/ProductPreview.tsx';
import { Features } from './components/Features.tsx';
import { HowItWorks } from './components/HowItWorks.tsx';
import { PrivacySection } from './components/PrivacySection.tsx';
import { FaqSection } from './components/FaqSection.tsx';
import { FinalCtaFooter } from './components/FinalCtaFooter.tsx';

export default function App() {
  const [activeSection, setActiveSection] = useState<string>('overview');

  // Scroll-spy for centered pill navigation
  useEffect(() => {
    const sections = NAV_ITEMS.map((item) => document.getElementById(item.id)).filter(
      (el): el is HTMLElement => el !== null
    );
    if (sections.length === 0) return;

    const observer = new IntersectionObserver(
      (entries) => {
        const visible = entries
          .filter((entry) => entry.isIntersecting)
          .sort((a, b) => b.intersectionRatio - a.intersectionRatio);
        if (visible[0]?.target.id) {
          setActiveSection(visible[0].target.id);
        }
      },
      { rootMargin: '-28% 0px -56% 0px', threshold: [0, 0.2, 0.5, 0.8] }
    );

    sections.forEach((section) => observer.observe(section));
    return () => observer.disconnect();
  }, []);

  // Gentle scroll entrance animations (disabled automatically for reduced motion)
  useEffect(() => {
    const elements = document.querySelectorAll('.reveal');
    if (
      elements.length === 0 ||
      window.matchMedia('(prefers-reduced-motion: reduce)').matches
    ) {
      elements.forEach((el) => el.classList.add('is-visible'));
      return;
    }

    const observer = new IntersectionObserver(
      (entries) => {
        entries.forEach((entry) => {
          if (entry.isIntersecting) {
            entry.target.classList.add('is-visible');
            observer.unobserve(entry.target);
          }
        });
      },
      { threshold: 0.04, rootMargin: '0px 0px 40px 0px' }
    );

    elements.forEach((el) => observer.observe(el));
    return () => observer.disconnect();
  }, []);

  return (
    <>
      <a href="#main" className="skip-link">
        Skip to content
      </a>

      <Navbar activeSection={activeSection} />

      <main id="main">
        <Hero />
        <ProductPreview />
        <Features />
        <HowItWorks />
        <PrivacySection />
        <FaqSection />
      </main>

      <FinalCtaFooter />
    </>
  );
}
