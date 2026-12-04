// The protocols the engine knows, read once for the whole window.
import { useEffect, useState } from 'react';
import type { Output } from '@logica/api';
import { client } from '../bridge.ts';

export type Protocols = Output<'protocol.list'>['protocols'];
export type Protocol = Protocols[number];

let known: Promise<Protocols> | null = null;

export function useProtocols(): Protocols {
  const [protocols, setProtocols] = useState<Protocols>([]);
  useEffect(() => {
    let alive = true;
    known ??= client.run('protocol.list', {}).then((p) => p.protocols);
    known.then((p) => alive && setProtocols(p)).catch(() => (known = null));
    return () => {
      alive = false;
    };
  }, []);
  return protocols;
}
