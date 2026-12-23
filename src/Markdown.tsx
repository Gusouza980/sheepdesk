import { openUrl } from "@tauri-apps/plugin-opener";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { tr } from "./i18n";

/**
 * Markdown vindo do modelo ou do GitHub. HTML embutido não é interpretado, imagens
 * não são carregadas e os links abrem no navegador.
 */
export default function Markdown({ text }: { text: string }) {
  return (
    <div className="markdown">
      <ReactMarkdown
        remarkPlugins={[remarkGfm]}
        components={{
          a: ({ href, children }) => (
            <a
              href={href}
              title={href}
              onClick={(e) => {
                e.preventDefault();
                if (href && /^https?:\/\//i.test(href)) openUrl(href);
              }}
            >
              {children}
            </a>
          ),
          // O endereço fica à vista: quem publica precisa saber o que o GitHub vai carregar.
          img: ({ alt, src }) => (
            <span className="muted">
              {tr.system.image(alt || tr.system.noDescription)} · {String(src ?? "")}]
            </span>
          ),
        }}
      >
        {text}
      </ReactMarkdown>
    </div>
  );
}
