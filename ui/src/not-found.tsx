// The page for an address that names nothing.
import { PageHead } from "./page-head";
import { Link } from "./router";

const HOLES = Array.from({ length: 19 }, (_, i) => -740 + i * 80);

/** A film leader's countdown frame, 404 where its number stands. */
function Countdown() {
  return (
    <svg className="countdown" viewBox="-750 -300 1500 600" aria-hidden="true">
      <rect className="countdown-film" x="-750" y="-300" width="1500" height="600" />
      {HOLES.map((x) => (
        <g key={x} className="countdown-hole">
          <rect x={x} y="-279" width="44" height="30" rx="7" />
          <rect x={x} y="249" width="44" height="30" rx="7" />
        </g>
      ))}
      <rect className="countdown-frame" x="-750" y="-228" width="1500" height="456" />
      <path className="countdown-sweep" d="M0 0V-228H750V228H319Z" />
      <g className="countdown-lines">
        <path d="M-750 0H750M0 -228V228" />
        <circle r="205" />
        <circle r="182" />
      </g>
      <circle className="countdown-frame" r="160" />
      {/* 404 in Inter Tight's own shapes, heavier than any text here. */}
      <path
        className="countdown-figures"
        d="M-154.3,39.8V16.7L-104.2-62.2H-83.8V-30.9H-95.7L-125,15.5V16.5H-52.4V39.8ZM-95.3,60V32.7L-94.7,22.5V-62.2H-67.1V60ZM3,61.6Q-13.3,61.6-24.8,54.2Q-36.4,46.7-42.5,32.8Q-48.7,18.8-48.7-1.1Q-48.7-20.8-42.5-34.9Q-36.4-49-24.8-56.4Q-13.2-63.9,3-63.9Q19.3-63.9,30.8-56.4Q42.4-48.9,48.6-34.9Q54.7-20.8,54.7-1Q54.7,18.8,48.6,32.8Q42.4,46.7,30.9,54.2Q19.4,61.6,3,61.6ZM3,37.5Q9.9,37.5,14.6,33.1Q19.4,28.6,21.8,20Q24.3,11.4,24.3-1Q24.3-13.5,21.8-22.2Q19.4-30.8,14.6-35.4Q9.9-39.9,3-39.9Q-7.3-39.9-12.8-29.8Q-18.3-19.7-18.3-1Q-18.3,11.4-15.9,20Q-13.4,28.6-8.6,33.1Q-3.8,37.5,3,37.5ZM59.3,39.8V16.7L109.4-62.2H129.8V-30.9H118L88.6,15.5V16.5H161.3V39.8ZM118.3,60V32.7L119,22.5V-62.2H146.6V60Z"
      />
    </svg>
  );
}

/** An unknown path, or an item address whose id is malformed or names nothing. */
export function NotFound() {
  return (
    <section className="not-found">
      <Countdown />
      <PageHead title="Page not found" />
      <Link className="button" to="/">
        Library
      </Link>
    </section>
  );
}
