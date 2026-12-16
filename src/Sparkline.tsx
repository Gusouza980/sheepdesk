import { useId } from "react";

type Props = {
  values: number[];
  max?: number;
  warnAt?: number;
  width?: number;
  height?: number;
  label?: string;
};

/** Mini gráfico SVG de série temporal com cor dinâmica por limiar. */
export default function Sparkline({ values, max = 100, warnAt = 80, width = 84, height = 22, label }: Props) {
  const rawId = useId();
  const gradId = `spark-${rawId.replace(/[^a-zA-Z0-9_-]/g, "")}`;
  const safeMax = max > 0 && Number.isFinite(max) ? max : 100;
  const last = values.length > 0 && Number.isFinite(values[values.length - 1]) ? values[values.length - 1] : 0;

  const color = last >= safeMax * 0.95 ? "#ff5c6c" : last >= warnAt ? "#ffb84d" : "#39ff76";

  if (values.length < 2) {
    const midY = (height / 2).toFixed(1);
    return (
      <svg
        className="sparkline"
        width={width}
        height={height}
        viewBox={`0 0 ${width} ${height}`}
        role={label ? "img" : undefined}
        aria-label={label}
        aria-hidden={label ? undefined : true}
      >
        <line
          x1={0}
          y1={midY}
          x2={width}
          y2={midY}
          stroke={color}
          strokeOpacity={0.3}
          strokeWidth={1.2}
          strokeDasharray="2 2"
        />
      </svg>
    );
  }

  const pad = 2;
  const usableH = Math.max(1, height - pad * 2);
  const coords = values.map((v, i) => {
    const clamped = Math.max(0, Math.min(safeMax, Number.isFinite(v) ? v : 0));
    const x = (i / (values.length - 1)) * width;
    const y = pad + (1 - clamped / safeMax) * usableH;
    return `${x.toFixed(1)},${y.toFixed(1)}`;
  });

  const polylinePoints = coords.join(" ");
  const polygonPoints = `${polylinePoints} ${width.toFixed(1)},${height} 0,${height}`;

  return (
    <svg
      className="sparkline"
      width={width}
      height={height}
      viewBox={`0 0 ${width} ${height}`}
      role={label ? "img" : undefined}
      aria-label={label}
      aria-hidden={label ? undefined : true}
    >
      <defs>
        <linearGradient id={gradId} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stopColor={color} stopOpacity={0.28} />
          <stop offset="100%" stopColor={color} stopOpacity={0.02} />
        </linearGradient>
      </defs>
      <polygon points={polygonPoints} fill={`url(#${gradId})`} />
      <polyline
        points={polylinePoints}
        fill="none"
        stroke={color}
        strokeWidth={1.6}
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}
