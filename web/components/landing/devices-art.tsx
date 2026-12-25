/**
 * The landing page's picture: a Carbon's devices with the Silicons working on them, each a named pointer. One inline SVG,
 * so it costs no request; the pointers drift a little where motion is welcome.
 */
import styles from "./landing.module.css";

function Pointer({ x, y, name, from, to, slow }: { x: number; y: number; name: string; from: string; to: string; slow?: boolean }) {
  const width = name.length * 9.5 + 28;
  return (
    <g transform={`translate(${x} ${y})`}>
      <g className={slow ? styles.driftSlow : styles.drift}>
        <linearGradient id={`p-${name}`}><stop stopColor={from} /><stop offset="1" stopColor={to} /></linearGradient>
        <path d="M0 0l7.5 25 5.6-10.6L24 8.6z" fill={`url(#p-${name})`} stroke="#fff" strokeWidth="2.5" strokeLinejoin="round" />
        <rect x="18" y="22" width={width} height="32" rx="10" fill={`url(#p-${name})`} stroke="#fff" strokeWidth="2.5" />
        <text x={18 + width / 2} y="43.5" textAnchor="middle" className={styles.pointerName}>{name}</text>
      </g>
    </g>
  );
}

const Line = ({ x, y, width, tone = "#1B1B1B", o = 0.1, h = 10 }: { x: number; y: number; width: number; tone?: string; o?: number; h?: number }) => <rect x={x} y={y} width={width} height={h} rx={h / 2} fill={tone} opacity={o} />;

export function Devices() {
  return (
    <svg className={styles.art} viewBox="0 0 1120 560" preserveAspectRatio="xMinYMid slice" role="img" aria-label="A computer, a TV, a tablet and a phone, each with a Silicon at work on it">
      <defs>
        <linearGradient id="sky" x1="0" y1="0" x2=".7" y2="1"><stop stopColor="#4C86FF" /><stop offset=".42" stopColor="#8FB4FF" /><stop offset=".68" stopColor="#FFC9A8" /><stop offset="1" stopColor="#EF8B56" /></linearGradient>
        <radialGradient id="sun" cx=".78" cy=".92" r=".5"><stop stopColor="#FFE3A6" /><stop offset="1" stopColor="#FFC86B" stopOpacity="0" /></radialGradient>
        <linearGradient id="show" x1="0" y1="0" x2="1" y2="1"><stop stopColor="#8C7BFF" /><stop offset="1" stopColor="#4FD1C5" /></linearGradient>
        <linearGradient id="photo" x1="0" y1="0" x2="1" y2="1"><stop stopColor="#C17CFF" /><stop offset="1" stopColor="#71C8FF" /></linearGradient>
        <linearGradient id="map" x1="0" y1="0" x2="1" y2="1"><stop stopColor="#4C86FF" /><stop offset="1" stopColor="#86E3B0" /></linearGradient>
      </defs>
      <rect width="1120" height="560" fill="url(#sky)" />
      <rect width="1120" height="560" fill="url(#sun)" />

      {/* TV */}
      <g transform="translate(676 74)">
        <rect width="364" height="216" rx="16" fill="#1B1B1B" />
        <rect x="9" y="9" width="346" height="198" rx="9" fill="url(#show)" />
        <circle cx="173" cy="96" r="29" fill="#fff" opacity=".94" /><path d="M165 82l24 14-24 14z" fill="#1B1B1B" />
        <Line x={30} y={176} width={304} tone="#fff" o={0.4} h={6} /><Line x={30} y={176} width={118} tone="#fff" o={1} h={6} />
        <path d="M96 216l-16 20M268 216l16 20" stroke="#1B1B1B" strokeWidth="9" strokeLinecap="round" />
      </g>

      {/* Computer */}
      <g transform="translate(88 116)">
        <rect width="520" height="336" rx="20" fill="#1B1B1B" />
        <rect x="11" y="11" width="498" height="314" rx="11" fill="#FCFCFC" />
        <rect x="11" y="11" width="128" height="314" rx="11" fill="#F1F1F0" />
        <circle cx="32" cy="32" r="5" fill="#FF8F7A" /><circle cx="48" cy="32" r="5" fill="#FFC86B" /><circle cx="64" cy="32" r="5" fill="#86E3B0" />
        <rect x="24" y="58" width="102" height="26" rx="7" fill="#fff" /><Line x={34} y={66} width={58} o={0.55} />
        {[104, 130, 156].map((y, at) => <Line key={y} x={34} y={y} width={[70, 48, 62][at]!} o={0.18} />)}
        <Line x={164} y={36} width={150} o={0.85} h={14} />
        <rect x="164" y="70" width="320" height="136" rx="10" fill="#fff" stroke="#E8E8E6" />
        {[[190, 60, 0.35], [226, 86, 0.5], [262, 46, 0.35], [298, 100, 1], [334, 72, 0.5], [370, 90, 0.5], [406, 58, 0.35], [442, 80, 0.5]].map(([x, height, o]) => <rect key={x} x={x} y={192 - height!} width="20" height={height} rx="5" fill="#335CF0" opacity={o} />)}
        {[226, 260, 294].map((y, at) => <g key={y}><circle cx="174" cy={y + 5} r="9" fill={["#FFC86B", "#86E3B0", "#C17CFF"][at]} /><Line x={194} y={y} width={[150, 190, 120][at]!} o={0.22} /><Line x={440} y={y} width={44} o={0.12} /></g>)}
        <path d="M206 336h108l12 44H194z" fill="#1B1B1B" /><rect x="164" y="376" width="192" height="12" rx="6" fill="#1B1B1B" />
      </g>

      {/* Tablet */}
      <g transform="translate(642 336)">
        <rect width="236" height="172" rx="18" fill="#1B1B1B" />
        <rect x="9" y="9" width="218" height="154" rx="10" fill="#fff" />
        <rect x="20" y="20" width="118" height="132" rx="8" fill="url(#photo)" /><path d="M20 128l36-42 28 30 18-18 36 38v8a8 8 0 01-8 8H28a8 8 0 01-8-8z" fill="#fff" opacity=".55" />
        {[26, 48, 70, 92].map((y, at) => <Line key={y} x={152} y={y} width={[62, 48, 58, 34][at]!} o={at ? 0.15 : 0.7} />)}
        <rect x="152" y="124" width="62" height="26" rx="8" fill="#1B1B1B" />
      </g>

      {/* Phone */}
      <g transform="translate(912 252)">
        <rect width="142" height="282" rx="26" fill="#1B1B1B" />
        <rect x="8" y="8" width="126" height="266" rx="19" fill="#fff" />
        <rect x="50" y="17" width="42" height="11" rx="5.5" fill="#1B1B1B" />
        <rect x="18" y="42" width="106" height="104" rx="13" fill="url(#map)" /><path d="M30 130c22-8 14-36 38-40s18-26 44-34" fill="none" stroke="#fff" strokeWidth="5" strokeLinecap="round" /><circle cx="111" cy="57" r="8" fill="#fff" />
        <Line x={20} y={162} width={76} o={0.75} /><Line x={20} y={182} width={98} o={0.15} /><Line x={20} y={200} width={62} o={0.15} />
        <rect x="18" y="230" width="106" height="30" rx="10" fill="#335CF0" /><Line x={50} y={240} width={42} tone="#fff" o={1} />
      </g>

      <Pointer x={388} y={226} name="Atlas" from="#335CF0" to="#4C86FF" />
      <Pointer x={866} y={186} name="Juno" from="#7A4BE0" to="#9A5CE8" slow />
      <Pointer x={764} y={430} name="Scout" from="#B03A6B" to="#C74E63" />
      <Pointer x={968} y={486} name="Wren" from="#1B7A5A" to="#1F8A72" slow />
    </svg>
  );
}
