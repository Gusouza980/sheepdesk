FROM nginx:alpine
COPY nginx.conf /etc/nginx/conf.d/default.conf
COPY i18n-pt.js i18n-en.js i18n.js ui.js mfa.js app.js push.js digest.js works.js prs.js sw.js style.css manifest.webmanifest icon-256.png icon-512.png /usr/share/nginx/html/
# O projeto Supabase vem de SUPABASE_URL e SUPABASE_PUBLISHABLE_KEY, lidas quando o container sobe:
# o script escreve config.js e o index.html (com o CSP daquele projeto).
COPY index.html /usr/share/sheepdesk/index.html
COPY 40-sheepdesk-config.sh /docker-entrypoint.d/40-sheepdesk-config.sh
RUN rm -f /usr/share/nginx/html/index.html && chmod 755 /docker-entrypoint.d/40-sheepdesk-config.sh
EXPOSE 80
