# Usar um PostgreSQL próprio no lugar do Supabase

Situação: **viável, testado em ambiente descartável em 26/12/2026.** Nada foi implementado.

## O que foi testado
PostgreSQL 17 comum (imagem oficial), com três serviços ao lado: PostgREST (API), GoTrue (login) e nginx
(junta os dois no mesmo endereço). São os mesmos programas abertos que o Supabase usa.

- O SQL do acesso remoto e o da organização instalaram sem mudança, e o código do app também não mudou.
- Passaram os 8 testes que o app já tem contra um servidor real: acesso remoto, duas etapas, isolamento entre
  organizações, convites, revisão, skills, trabalho em equipe e entregas.
- O dono do banco **não precisa ser superusuário**: com `CREATEROLE` e um banco só dele, tudo passou.
- Quatro desses testes têm um segundo cenário, em que outro papel instalou o banco. Ele só passa com os
  privilégios que o Supabase dá ao papel `postgres`. É o caso de instalar com um papel e administrar com outro:
  o guia deve mandar usar sempre o mesmo.
- API, login e nginx usaram cerca de 150 MB de memória, sem contar o banco.

## O que falta para virar uma opção do app
1. Um pacote pronto (Docker Compose) com API, login e nginx, mais o SQL que cria papéis e esquema `auth`.
2. Geração dos segredos no computador da pessoa, HTTPS e o gancho de cadastro da organização.
3. A opção "PostgreSQL próprio" na montagem, nos dois idiomas, com a conferência de cada item.
4. Guia de atualização e de backup.

## Não testado
- Bancos gerenciados (RDS, Cloud SQL, Neon): dependem de permitir criar papéis.
- Versões do PostgreSQL diferentes da 17, e conexão por pooler.
- A página do celular e o app em uso real nesse ambiente.

## MySQL
Continua fora: não tem a proteção por linha em que as regras de acesso se apoiam, e a API e o login usados
aqui só funcionam com PostgreSQL. Exigiria servidor e regras próprios, mantidos em paralelo.
