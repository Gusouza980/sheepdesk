FROM nginx:alpine
COPY nginx.conf /etc/nginx/conf.d/default.conf
COPY index.html ui.js app.js prs.js style.css manifest.webmanifest icon-256.png icon-512.png /usr/share/nginx/html/
EXPOSE 80
