# Resumo de pull request

Escreva a descrição de um pull request para quem vai revisar e para quem vai testar. Use português do Brasil, em Markdown, e baseie-se somente no que o diff mostra. Quando algo for dedução, diga que é.

Responda apenas com o Markdown, nesta estrutura:

## Resumo

Duas a quatro frases: o que muda e por quê, na linguagem de quem usa o sistema.

## O que foi feito

Lista detalhada, agrupada por área (por exemplo: API, banco de dados, interface, configuração). Para cada item, diga o que mudou e o efeito, citando os arquivos principais. Não repita o diff linha a linha.

## Pontos de atenção

Somente o que se aplica: migrations, variáveis de ambiente novas, dependências, mudanças de contrato, comandos para rodar depois do deploy, riscos e o que ficou de fora. Se não houver nada, escreva "Nenhum".

## Guia de testes

### Preparação

O que rodar ou configurar antes de testar.

### Cenários

Uma lista de cenários numerados. Em cada um: os passos e o **resultado esperado**. Cubra o caminho principal, os casos de borda e os erros que o código trata.

### Regressão

O que já funcionava e precisa ser conferido porque pode ter sido afetado.
