#!/bin/sh
# Roda na subida do container (/docker-entrypoint.d/): confere SUPABASE_URL e
# SUPABASE_PUBLISHABLE_KEY e escreve config.js e o index.html com o CSP daquele projeto.
#
# Os valores nunca são interpretados pelo shell e só chegam aos arquivos depois de passar por uma
# lista fechada de caracteres. Com problema, a página mostra o que fazer e o log diz o motivo,
# sem repetir o valor (em inglês e em português: aqui não há como saber o idioma). As mesmas regras valem no app (src-tauri/src/remote_server.rs).
set -eu
LC_ALL=C
export LC_ALL

TEMPLATE=${SHEEPDESK_TEMPLATE:-/usr/share/sheepdesk/index.html}
ROOT=${SHEEPDESK_ROOT:-/usr/share/nginx/html}
url=${SUPABASE_URL:-}
key=${SUPABASE_PUBLISHABLE_KEY:-}
problem=
origin=

# Imprime a origem (https://dominio[:porta]) ou falha.
check_url() {
  value=${1%/}
  [ "${#value}" -le 300 ] || return 1
  # Qualquer outro caractere (aspas, espaço, quebra de linha, ;, @, *, ?, #) é recusado.
  case $value in *[!A-Za-z0-9.:/-]*) return 1 ;; esac
  value=$(printf %s "$value" | tr 'A-Z' 'a-z')
  case $value in
    https://*) scheme=https; rest=${value#https://} ;;
    http://*) scheme=http; rest=${value#http://} ;;
    *) return 1 ;;
  esac
  host=${rest%%:*}
  port=
  if [ "$host" != "$rest" ]; then
    port=${rest#*:}
    case $port in '' | 0* | *[!0-9]* | ??????*) return 1 ;; esac
    [ "$port" -ge 1 ] && [ "$port" -le 65535 ] || return 1
    # A porta padrão some, como no navegador.
    if [ "$scheme$port" = https443 ] || [ "$scheme$port" = http80 ]; then port=; fi
  fi
  case $host in '' | */* | .* | *. | *..* | -* | *- | *.-* | *-.*) return 1 ;; esac
  case $host in
    127.0.0.1 | localhost) ;;
    *.*) [ "$scheme" = https ] || return 1 ;;
    *) return 1 ;;
  esac
  printf '%s://%s%s' "$scheme" "$host" "${port:+:$port}"
}

# Diz o tipo da chave: public, secret ou invalid.
key_kind() {
  case $1 in sb_secret_*) echo secret; return ;; esac
  if [ "${#1}" -gt 2000 ]; then echo invalid; return; fi
  case $1 in
    *[!A-Za-z0-9._-]*) echo invalid ;;
    sb_publishable_*.*) echo invalid ;;
    sb_publishable_?*) echo public ;;
    *.*.*.*) echo invalid ;;
    ?*.?*.?*)
      # Chave antiga: um JWT. Só a que declara o papel "anon" serve.
      body=${1#*.}
      body=$(printf %s "${body%%.*}" | tr '_-' '/+')
      while [ $((${#body} % 4)) -ne 0 ]; do body="$body="; done
      claims=$(printf %s "$body" | base64 -d 2>/dev/null | tr -d ' \t\r\n\000' || true)
      case $claims in
        *service_role* | *\\*) echo secret ;;
        *'"role":"anon"'*) echo public ;;
        *) echo invalid ;;
      esac ;;
    *) echo invalid ;;
  esac
}

if [ -z "$url" ] && [ -z "$key" ]; then problem=missing
elif [ -z "$url" ]; then problem=missing-url
elif [ -z "$key" ]; then problem=missing-key
else
  case $(key_kind "$key") in
    secret) problem=secret-key ;;
    invalid) problem=bad-key ;;
  esac
  if [ "$problem" != secret-key ]; then
    if origin=$(check_url "$url"); then :; else problem=bad-url; fi
  fi
fi

if [ -n "$problem" ]; then
  connect="'none'"
  config="window.SHEEPDESK_CONFIG = {\"problem\":\"$problem\"};"
  case $problem in
    secret-key)
      echo "SheepDesk: SUPABASE_PUBLISHABLE_KEY contains a SECRET key. It was ignored; use the publishable one (sb_publishable_...) and rotate the secret in the Supabase dashboard." >&2
      echo "SheepDesk: SUPABASE_PUBLISHABLE_KEY traz uma chave SECRETA. Ela foi ignorada; use a publishable (sb_publishable_...) e troque a secreta no painel do Supabase." >&2 ;;
    *)
      echo "SheepDesk: missing or invalid configuration ($problem). Set SUPABASE_URL and SUPABASE_PUBLISHABLE_KEY and restart." >&2
      echo "SheepDesk: configuração incompleta ou inválida ($problem). Defina SUPABASE_URL e SUPABASE_PUBLISHABLE_KEY e reinicie." >&2 ;;
  esac
else
  connect=$origin
  config="window.SHEEPDESK_CONFIG = {\"url\":\"$origin\",\"key\":\"$key\"};"
  echo "SheepDesk: using / usando $origin"
fi

# Escreve ao lado e troca de uma vez: ninguém recebe um arquivo pela metade.
printf '%s\n' "$config" > "$ROOT/config.js.new"
sed "s|__SUPABASE_ORIGIN__|$connect|g" "$TEMPLATE" > "$ROOT/index.html.new"
chmod 644 "$ROOT/config.js.new" "$ROOT/index.html.new"
mv -f "$ROOT/config.js.new" "$ROOT/config.js"
mv -f "$ROOT/index.html.new" "$ROOT/index.html"
