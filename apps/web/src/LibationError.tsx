import { libationHelp } from "./libationHelp";

/** A Libation failure in words a listener can act on, with the raw detail behind a disclosure. */
export function LibationError({ detail }: { detail: string; }) {
  return <div className="audible-error" role="alert">
    <p>{libationHelp(detail)}</p>
    <details><summary>Details</summary><pre>{detail}</pre></details>
  </div>;
}
