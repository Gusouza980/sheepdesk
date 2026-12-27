// Service worker do SheepDesk: só avisos (Web Push). Sem cache offline e sem interceptar
// requisições: o app continua indo sempre à rede, como antes.
//
// O aviso chega cifrado do computador do usuário. Aqui ele só vira uma notificação com título,
// o nome do projeto e um link para uma tela do app. Nada de HTML, e o link é conferido.
"use strict";

// As únicas telas que um aviso pode abrir (as mesmas rotas de prs.js).
const ROUTE = /^#\/(resumo|p\/[0-9a-f-]{36}(\/(prs|trabalhos|trabalho\/[\w-]{1,100}\/resumo|pr\/\d{1,10}\/(resumo|arquivos|review)|tarefas\/(a-fazer|andamento|revisao|concluido)))?)?$/;

function safeLink(url) {
  return typeof url === "string" && ROUTE.test(url) ? url : "#/";
}

function clip(text, max) {
  return typeof text === "string" ? text.replace(/[\u0000-\u001f\u007f]/g, " ").trim().slice(0, max) : "";
}

// Monta a notificação a partir do que veio no push (texto puro, cortado).
function notificationOf(data) {
  const d = data && typeof data === "object" ? data : {};
  return {
    title: clip(d.title, 80) || "SheepDesk",
    options: {
      body: clip(d.body, 120),
      tag: clip(d.tag, 64) || "sheepdesk",
      renotify: true,
      icon: "icon-256.png",
      badge: "icon-256.png",
      // O texto já chega pronto, no idioma do computador; `lang` só entra se ele disser qual é.
      ...(/^[a-z]{2}(-[A-Z]{2})?$/.test(d.lang) ? { lang: d.lang } : {}),
      data: { url: safeLink(d.url) },
    },
  };
}

self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (event) => event.waitUntil(self.clients.claim()));

self.addEventListener("push", (event) => {
  let data = null;
  try { data = event.data ? event.data.json() : null; } catch { data = null; }
  const { title, options } = notificationOf(data);
  event.waitUntil(self.registration.showNotification(title, options));
});

// Tocar no aviso: foca o app (se aberto) e leva à tela do link; senão, abre o app nela.
self.addEventListener("notificationclick", (event) => {
  event.notification.close();
  const link = safeLink(event.notification.data && event.notification.data.url);
  event.waitUntil((async () => {
    const scope = self.registration.scope;
    const windows = await self.clients.matchAll({ type: "window", includeUncontrolled: true });
    const mine = windows.find((c) => c.url.startsWith(scope));
    if (mine) {
      await mine.focus();
      mine.postMessage({ type: "sheepdesk-open", url: link });
      return;
    }
    await self.clients.openWindow(scope + link);
  })());
});
