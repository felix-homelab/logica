// One setting of a protocol or of an analog source, as the engine describes it: a switch, a
// choice or a number with its unit and limits.
import type { Output } from '@logica/api';
import { NumberField, Select, Switch } from '@logica/ui';

type Spec = Output<'protocol.list'>['protocols'][number]['settings'][number];
type Setting = string | number | boolean;

export function SettingField({ spec, value, onChange }: { spec: Spec; value: Setting | undefined; onChange: (v: Setting) => void }) {
  const k = spec.kind;
  if (k.kind === 'boolean') return <Switch label={spec.label} {...(spec.help ? { note: spec.help } : {})} value={Boolean(value ?? k.default)} onChange={onChange} />;
  if (k.kind === 'choice') {
    return <Select label={spec.label} value={String(value ?? k.default)} options={k.options.map(([v, label]) => ({ value: v, label }))} onChange={onChange} />;
  }
  return (
    <NumberField
      label={k.unit ? `${spec.label} (${k.unit})` : spec.label}
      {...(spec.help ? { note: spec.help } : {})}
      {...(k.min !== null && k.min !== undefined ? { min: k.min } : {})}
      {...(k.max !== null && k.max !== undefined ? { max: k.max } : {})}
      value={Number(value ?? k.default)}
      onChange={onChange}
    />
  );
}
