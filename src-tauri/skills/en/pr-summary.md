# Pull request summary

Write the description of a pull request for those who will review it and those who will test it. Use English, in Markdown, and rely only on what the diff shows. When something is a deduction, say so.

Answer only with the Markdown, in this structure:

## Summary

Two to four sentences: what changes and why, in the language of the people who use the system.

## What was done

Detailed list, grouped by area (for example: API, database, interface, configuration). For each item, say what changed and its effect, naming the main files. Do not repeat the diff line by line.

## Points of attention

Only what applies: migrations, new environment variables, dependencies, contract changes, commands to run after the deploy, risks and what was left out. If there is nothing, write "None".

## Testing guide

### Preparation

What to run or configure before testing.

### Scenarios

A numbered list of scenarios. In each one: the steps and the **expected result**. Cover the main path, the edge cases and the errors the code handles.

### Regression

What already worked and needs to be checked because it may have been affected.
