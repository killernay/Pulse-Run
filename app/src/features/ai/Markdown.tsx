import React from 'react';
import { parseMarkdown, type Inline } from './mdParse';

function Inlines({ c }: { c: Inline[] }) {
  return (
    <>
      {c.map((n, i) => {
        switch (n.t) {
          case 'text':
            return <React.Fragment key={i}>{n.v}</React.Fragment>;
          case 'code':
            return <code key={i}>{n.v}</code>;
          case 'strong':
            return <strong key={i}><Inlines c={n.c} /></strong>;
          case 'em':
            return <em key={i}><Inlines c={n.c} /></em>;
        }
      })}
    </>
  );
}

/** Renders model markdown as React elements (no HTML injection). */
export function Markdown({ text }: { text: string }) {
  return (
    <div className="ai-md">
      {parseMarkdown(text).map((b, i) => {
        switch (b.t) {
          case 'h':
            return b.level === 1 ? <h3 key={i}><Inlines c={b.c} /></h3> : <h4 key={i}><Inlines c={b.c} /></h4>;
          case 'p':
            return <p key={i}><Inlines c={b.c} /></p>;
          case 'ul':
            return <ul key={i}>{b.items.map((it, j) => <li key={j}><Inlines c={it} /></li>)}</ul>;
          case 'ol':
            return <ol key={i}>{b.items.map((it, j) => <li key={j}><Inlines c={it} /></li>)}</ol>;
          case 'table':
            return (
              <div key={i} className="ai-md-table">
                <table>
                  <thead>
                    <tr>
                      {b.head.map((c, j) => (
                        <th key={j} scope="col" style={b.align[j] ? { textAlign: b.align[j]! } : undefined}><Inlines c={c} /></th>
                      ))}
                    </tr>
                  </thead>
                  <tbody>
                    {b.rows.map((row, r) => (
                      <tr key={r}>
                        {row.map((c, j) => (
                          <td key={j} style={b.align[j] ? { textAlign: b.align[j]! } : undefined}><Inlines c={c} /></td>
                        ))}
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            );
        }
      })}
    </div>
  );
}
