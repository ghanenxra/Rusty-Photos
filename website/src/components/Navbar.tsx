import { useEffect, useState } from 'react';
import { LINKS, NAV_ITEMS, RELEASE } from '../data.ts';
import { CloseIcon, DownloadIcon, MenuIcon } from './Icons.tsx';

interface NavbarProps {
  activeSection: string;
}

export function Navbar({ activeSection }: NavbarProps) {
  const [scrolled, setScrolled] = useState(false);
  const [menuOpen, setMenuOpen] = useState(false);

  useEffect(() => {
    const onScroll = () => setScrolled(window.scrollY > 36);
    onScroll();
    window.addEventListener('scroll', onScroll, { passive: true });
    return () => window.removeEventListener('scroll', onScroll);
  }, []);

  useEffect(() => {
    if (!menuOpen) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setMenuOpen(false);
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [menuOpen]);

  return (
    <>
      <header className={`site-header${scrolled ? ' is-scrolled' : ''}`}>
        <div className="container nav-inner">
          <a href="#overview" className="brand dark-focus" aria-label="RustyPhotos home">
            <img
              src="./assets/icon.png"
              alt=""
              width={28}
              height={28}
              className="brand-icon"
            />
            <span>RustyPhotos</span>
          </a>

          <nav className="nav-pill" aria-label="Primary">
            {NAV_ITEMS.map((item) => {
              const isActive = activeSection === item.id;
              return (
                <a
                  key={item.id}
                  href={item.href}
                  className={`nav-link dark-focus${isActive ? ' is-active' : ''}`}
                  aria-current={isActive ? 'location' : undefined}
                >
                  {item.label}
                </a>
              );
            })}
          </nav>

          <div className="nav-actions">
            <a
              href={LINKS.downloadExe}
              download={RELEASE.filename}
              className="btn btn-cream btn-sm nav-cta-desktop dark-focus"
            >
              <DownloadIcon />
              <span>Download for Windows</span>
            </a>

            <button
              type="button"
              className="nav-toggle dark-focus"
              aria-expanded={menuOpen}
              aria-controls="mobile-nav"
              aria-label={menuOpen ? 'Close menu' : 'Open menu'}
              onClick={() => setMenuOpen((prev) => !prev)}
            >
              {menuOpen ? <CloseIcon /> : <MenuIcon />}
            </button>
          </div>
        </div>
      </header>

      <div
        id="mobile-nav"
        className={`mobile-menu${menuOpen ? ' is-open' : ''}`}
        aria-hidden={!menuOpen}
      >
        <nav className="mobile-menu-links" aria-label="Mobile">
          {NAV_ITEMS.map((item) => {
            const isActive = activeSection === item.id;
            return (
              <a
                key={item.id}
                href={item.href}
                className={`mobile-menu-link dark-focus${isActive ? ' is-active' : ''}`}
                aria-current={isActive ? 'location' : undefined}
                tabIndex={menuOpen ? undefined : -1}
                onClick={() => setMenuOpen(false)}
              >
                {item.label}
              </a>
            );
          })}
        </nav>
        <a
          href={LINKS.downloadExe}
          download={RELEASE.filename}
          className="btn btn-cream dark-focus"
          tabIndex={menuOpen ? undefined : -1}
          onClick={() => setMenuOpen(false)}
        >
          <DownloadIcon />
          <span>Download for Windows</span>
        </a>
      </div>
    </>
  );
}
