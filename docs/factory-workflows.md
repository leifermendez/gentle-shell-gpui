# Tres arranques de BBC Software Factory

Elige el flujo según lo que ya sabes. Los tres se escriben en el chat de BBC Shell. Cambia `N` por el número del issue y `owner/repo` por el repositorio de GitHub.

| Si tú… | Empieza en |
| --- | --- |
| Quieres agarrar un issue y aún no sabes cuál | [Flujo 1](#flujo-1-agarrar-un-issue) |
| Ya tienes un issue en mente | [Flujo 2](#flujo-2-ya-tienes-un-issue) |
| Quieres recapitular dónde quedó el trabajo | [Flujo 3](#flujo-3-recapitular) |

Cuando seleccionas un issue en la conversación, el panel **Run** muestra el diagrama de **BBC Software Factory** encima de la actividad reciente. Antes del primer informe, ves en gris los pasos comunes a todos los carriles. Ver el diagrama no inicia una ejecución.

El diagrama marca el progreso que informa Factory y deja en gris los pasos pendientes. Si aún no se conoce el carril, también incluye las etapas específicas que Factory ya haya indicado. Cuando se conoce, muestra la ruta de ese carril. Las llamadas a herramientas y las simulaciones no cuentan como etapas completadas.

## Una sola vez por máquina

Haz esto antes del primer `--apply`. `init` no pisa una configuración que ya exista. `doctor` solo comprueba.

```
Inicializa BBC Software Factory para owner/repo. Ejecuta exactamente:
bbc factory init --repo owner/repo
```

```
Comprueba Factory. Ejecuta exactamente:
bbc factory doctor
```

Si `doctor` falla, detente y corrige GitHub, los ejecutables o los dueños antes de seguir.

## Flujo 1: agarrar un issue

Todavía no tienes un número. Primero mira el tablero; después eliges.

1. Recapitula issues y PRs abiertos:

```
/daily
```

2. Elige un issue abierto que no esté reclamado por otra persona.
3. Continúa con el [flujo 2](#flujo-2-ya-tienes-un-issue) usando ese número.

`/daily` no arranca Factory y no mueve el panel. Solo te dice qué hay abierto.

## Flujo 2: ya tienes un issue

Ya conoces `N`. Puedes previsualizar y después aplicar.

1. Opcional: mira la siguiente etapa sin despachar trabajo ni cambiar el progreso del panel.

```
Previsualiza Factory del issue N, sin aplicar. Ejecuta exactamente:
bbc --contract factory run --issue N --repo owner/repo --dry-run --progress
```

2. Arranca la ejecución real para que Factory informe del progreso:

```
Ejecuta Factory sobre el issue N. Usa exactamente este comando, sin simulación:
bbc --contract factory run --issue N --repo owner/repo --progress --apply --until pr-ready
```

`--until` puede ser `plan`, `pr-open`, `reviewed`, `pr-ready` (por defecto) o `done`. El panel marca **Se detiene aquí** en esa meta.

3. Mira el panel: fases del carril, etapa **Siguiente**, métricas y el issue. En una ventana estrecha, la misma corrida aparece en la cabecera del chat.

4. Si Factory se detiene en `blocked` o `failed`:

```
Reintenta Factory del issue N. Ejecuta exactamente:
bbc --contract factory retry --issue N --repo owner/repo --progress --apply
```

5. Si hay que volver a una fase ya alcanzada, por ejemplo `implement`:

```
Vuelve Factory del issue N a la fase implement. Ejecuta exactamente:
bbc --contract factory rewind --issue N --repo owner/repo --to implement --progress --apply
```

`retry` y `rewind` sin `--apply` solo previsualizan. El panel no toma esa simulación.

## Flujo 3: recapitular

Quieres saber dónde quedó el trabajo, sin despachar etapas nuevas.

1. Estado del día: issues, PRs, CI y conflictos.

```
/daily
```

2. Si ya tienes un issue, traza su ciclo de vida. Es de solo lectura.

```
/pipeline --issue N
```

3. Abre la conversación de Factory y comprueba el número del issue. Si el informe local quedó atrás, BBC Shell consulta los últimos 50 comentarios del issue en GitHub y busca los comprobantes de tu cuenta para esa misma ejecución. Pulsa la línea de evidencias de una fase para ver su comentario. No repitas `--apply` solo para actualizar el panel.

   Por ejemplo, si la revisión 2 sustituye un bloqueo de la revisión 1, cuenta una sola fase. En la ruta de alto riesgo, tras completar `risk-scout`, **5/16 · Siguiente: Prueba que falla (RED)** significa que se completaron cuatro fases. No confirma que la quinta ya esté en marcha.

   Si faltan comprobantes o GitHub no responde, se conserva el último informe disponible. Los comentarios no contienen tiempos ni consumo de tokens, así que el panel no arrastra las métricas de una revisión anterior.

4. Si quieres la siguiente etapa de Factory sin ejecutarla:

```
Previsualiza Factory del issue N, sin aplicar. Ejecuta exactamente:
bbc --contract factory run --issue N --repo owner/repo --dry-run --progress
```

La previsualización no sustituye un informe real que el panel ya esté mostrando.

## Qué no hacer

- No uses `--dry-run` cuando quieras ver el panel avanzar.
- No omitas `--contract`, `--progress` ni `--apply` en una corrida real.
- No pidas a Factory que invente el número del issue: el flujo 1 termina cuando tú eliges `N`.
- No cierres issues ni mezcles PRs desde `/daily`. Ese comando solo audita y, si apruebas, publica comentarios.

## Lista de comprobación

- [ ] `bbc factory doctor` pasó en esta máquina.
- [ ] El issue `N` existe en `owner/repo`.
- [ ] La corrida real lleva `--contract`, `--progress` y `--apply`.
- [ ] El panel muestra **BBC Software Factory** y el número del issue.
- [ ] Una recapitulación (`/daily` o `/pipeline`) no se confunde con una ejecución.
