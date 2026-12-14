<div align="center">

<img src="../resources/logo.svg" width="112" height="112" alt="Logotipo de Argus">

# Argus

**Un administrador de tareas para Windows rápido, moderno y con información detallada**

<!-- languages:start · node scripts/lang-bar.mjs -->
<p align="center">
  <a href="../README.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/zh-CN-inactive-dark.svg"><img src="../docs/images/languages/zh-CN-inactive-light.svg" alt="简体中文" height="32"></picture></a>
  <a href="README.zh-TW.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/zh-TW-inactive-dark.svg"><img src="../docs/images/languages/zh-TW-inactive-light.svg" alt="繁體中文" height="32"></picture></a>
  <a href="README.en.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/en-inactive-dark.svg"><img src="../docs/images/languages/en-inactive-light.svg" alt="English" height="32"></picture></a>
  <a href="#argus"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/es-active-dark.svg"><img src="../docs/images/languages/es-active-light.svg" alt="Español" height="32"></picture></a>
  <a href="README.de.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/de-inactive-dark.svg"><img src="../docs/images/languages/de-inactive-light.svg" alt="Deutsch" height="32"></picture></a>
  <a href="README.ja.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/ja-inactive-dark.svg"><img src="../docs/images/languages/ja-inactive-light.svg" alt="日本語" height="32"></picture></a>
  <a href="README.ko.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/ko-inactive-dark.svg"><img src="../docs/images/languages/ko-inactive-light.svg" alt="한국어" height="32"></picture></a>
  <br>
  <a href="README.fr.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/fr-inactive-dark.svg"><img src="../docs/images/languages/fr-inactive-light.svg" alt="Français" height="32"></picture></a>
  <a href="README.ru.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/ru-inactive-dark.svg"><img src="../docs/images/languages/ru-inactive-light.svg" alt="Русский" height="32"></picture></a>
  <a href="README.tr.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/tr-inactive-dark.svg"><img src="../docs/images/languages/tr-inactive-light.svg" alt="Türkçe" height="32"></picture></a>
  <a href="README.pt-BR.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/pt-BR-inactive-dark.svg"><img src="../docs/images/languages/pt-BR-inactive-light.svg" alt="Português (Brasil)" height="32"></picture></a>
  <a href="README.uk.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/uk-inactive-dark.svg"><img src="../docs/images/languages/uk-inactive-light.svg" alt="Українська" height="32"></picture></a>
  <a href="README.ar.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/ar-inactive-dark.svg"><img src="../docs/images/languages/ar-inactive-light.svg" alt="العربية" height="32"></picture></a>
</p>
<!-- languages:end -->

<a href="https://argustask.com/es/"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/website/es-dark.svg"><img src="../docs/images/website/es-light.svg" alt="Sitio web y demo"></picture></a>

[![Última versión](https://img.shields.io/github/v/release/Ray-lea/Argus?include_prereleases=&sort=semver&label=%C3%9Altima+versi%C3%B3n&color=2f80ed)](https://github.com/Ray-lea/Argus/releases)
[![Descargas](https://img.shields.io/github/downloads/Ray-lea/Argus/total?label=Descargas&color=2ea44f)](https://github.com/Ray-lea/Argus/releases)
[![Plataforma](https://img.shields.io/static/v1?label=Plataforma&message=Windows+10+%2F+11+(x64+%C2%B7+ARM64)&color=0078D4)](#system-requirements)
[![Licencia](https://img.shields.io/static/v1?label=Licencia&message=AGPL-3.0-or-later&color=A42E2B&logo=gnu&logoColor=white)](../LICENSE)

<a href="https://trendshift.io/repositories/310031?utm_source=trendshift-badge&amp;utm_medium=badge&amp;utm_campaign=badge-trendshift-310031" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/trendshift/repositories/310031/daily" alt="Ray-lea/Argus | Trendshift" width="250" height="55"/></a>
<a href="https://trendshift.io/repositories/310031?utm_source=trendshift-badge&amp;utm_medium=badge&amp;utm_campaign=badge-trendshift-310031" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/trendshift/repositories/310031/daily?language=Rust" alt="Ray-lea/Argus | Trendshift Rust" width="250" height="55"/></a>
<a href="https://upstar.dev/r/Ray-lea/Argus"><picture><source media="(prefers-color-scheme: dark)" srcset="https://upstar.dev/badge/Ray-lea/Argus/day/windows-dark.svg"><img alt="Upstar: #1 Riser Of The Day in Windows, December 6, 2026" src="https://upstar.dev/badge/Ray-lea/Argus/day/windows.svg" width="250" height="55"></picture></a>

[Funciones](#features) · [Comparación](#comparison) · [Descarga](#download) · [Documentación](#documentation) · [Comunidad](#community)

</div>

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../docs/images/screenshot-en-dark.png">
  <img src="../docs/images/screenshot-en-light.png" alt="Página Procesos de Argus, con las aplicaciones ordenadas por nombre y su uso de recursos. Los gráficos muestran el último minuto de actividad de CPU, memoria, disco, red y GPU.">
</picture>

<sub>Vista previa de la interfaz en inglés.</sub>

<br>

Argus consulta directamente las API nativas de Windows mediante Rust. Su interfaz utiliza componentes nativos de GPUI Kit y gráficos que se desplazan con fluidez a la frecuencia de actualización de la pantalla. El nombre procede de Argos Panoptes, el gigante de cien ojos de la mitología griega.

<a id="comparison"></a>

## ⚡ Comparación con el Administrador de tareas de Windows

| | Argus | Administrador de tareas de Windows |
| --- | --- | --- |
| Cambio de página y ordenación | 28–52 ms | 127–871 ms |
| Arranque en frío | 739 ms | 2970 ms |
| Historial de uso de recursos | 30 días de forma predeterminada; muestra los procesos más activos en cualquier momento pasado | Los gráficos de rendimiento muestran los últimos 60 segundos |
| Lecturas de hardware | Temperatura de la CPU (requiere los sensores del kernel) y potencia, estado de los discos y atributos SMART | Sin temperatura de la CPU ni estado de los discos |
| Diagnóstico | Archivos en uso, conexiones y puertos, avisos de fugas de recursos | No disponible; las conexiones y los identificadores de archivo requieren el Monitor de recursos |

Los tiempos son medianas en un equipo inactivo, desde el clic (en un arranque en frío, desde que se inicia el programa) hasta que la ventana muestra completa la vista de destino. En un equipo ocupado la diferencia aumenta: ordenar en el Administrador de tareas de Windows tarda 2,5 segundos, mientras que Argus sigue por debajo de 100 ms. La comparación completa y las condiciones de medición están en [Comparación con el Administrador de tareas de Windows](../docs-en/start/comparison.md), en inglés.

<a id="features"></a>

## ✨ Funciones

<table>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/processes-es-dark.svg"><img src="../docs/images/features/processes-es-light.svg" width="390" alt="La página Procesos pasa de la vista de aplicaciones al árbol de procesos; después, una búsqueda de code deja Visual Studio Code y sus procesos secundarios"></picture><br><b>Procesos</b>: vistas por aplicación, árbol de procesos o lista; buscar, ordenar y finalizar árboles completos. Seleccione varios procesos para finalizarlos o cambiar su prioridad a la vez. Los programas que parecen tener fugas de identificadores o de procesos aparecen marcados.</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/performance-es-dark.svg"><img src="../docs/images/features/performance-es-light.svg" width="390" alt="La página Rendimiento muestra el uso, la velocidad, la temperatura y la potencia de la CPU, con un gráfico por cada núcleo P y E"></picture><br><b>Rendimiento</b>: carga por núcleo, velocidad, temperatura y potencia de la CPU, además de memoria, discos (con su estado y atributos SMART), red y GPU</td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/history-es-dark.svg"><img src="../docs/images/features/history-es-light.svg" width="390" alt="En la página Historial se elige 3 días en la lista de intervalos y luego se hace clic en dos periodos del gráfico; debajo aparecen los procesos más ocupados de cada uno"></picture><br><b>Historial</b>: tras elegir un intervalo, al hacer clic en un momento del gráfico se muestran los procesos más ocupados</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/files-es-dark.svg"><img src="../docs/images/features/files-es-light.svg" width="390" alt="Al arrastrar una hoja de cálculo a la ventana, un cuadro de diálogo indica que la utilizan Excel y el Explorador de Windows, y se finaliza uno de ellos"></picture><br><b>Archivos en uso</b>: al arrastrar un archivo o carpeta a la ventana se muestran los procesos que lo utilizan</td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/rules-es-dark.svg"><img src="../docs/images/features/rules-es-light.svg" width="390" alt="Se hace clic con el botón derecho en HandBrake, se establece la prioridad Baja y se activa el modo de eficiencia"></picture><br><b>Menú contextual</b>: establecer la prioridad, activar el modo de eficiencia o añadir una regla para cada inicio</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/ports-es-dark.svg"><img src="../docs/images/features/ports-es-light.svg" width="390" alt="Una búsqueda de 8080 en la página Conexiones encuentra el proceso que escucha en el puerto y el que está conectado a él, y se cierra la conexión"></picture><br><b>Conexiones y puertos</b>: buscar conexiones y sus procesos por puerto, y cerrarlas</td>
</tr>
<tr>
<td colspan="2" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/ai-es-dark.svg"><img src="../docs/images/features/ai-es-light.svg" width="806" alt="Un cliente de IA pregunta por qué el equipo se volvió lento ayer por la tarde y responde tras llamar a dos herramientas de Argus mediante MCP; al lado, la página Historial de Argus marca de 15:05 a 15:20 y muestra los procesos más activos de ese intervalo"></picture><br><b>Acceso de IA</b>: los clientes de IA de este equipo pueden consultar, solo en lectura, procesos, rendimiento, historial, servicios y elementos de inicio mediante MCP; desactivado de forma predeterminada (<a href="../docs-en/guide/settings/ai-access.md">guía</a>, en inglés)</td>
</tr>
</table>

<table>
<tr>
<td width="50%" valign="top"><b>Servicios y aplicaciones de inicio</b><br>Iniciar, detener y eliminar servicios, cambiar su tipo de inicio, y activar, desactivar o eliminar aplicaciones de inicio. Inicio incluye tareas programadas que no son del sistema y permite filtrar por «Ubicación».</td>
<td width="50%" valign="top"><b>Bandeja y monitores</b><br>El icono de la bandeja muestra el uso de CPU en tiempo real, y los monitores de escritorio y de la barra de tareas mantienen las lecturas a la vista; <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Esc</kbd> muestra u oculta la ventana</td>
</tr>
<tr>
<td width="50%" valign="top"><b>Sustitución del Administrador de tareas</b><br>Puede <a href="../docs-en/architecture/task-manager.md">sustituir el Administrador de tareas de Windows</a> —documentación en inglés— y abrirse con <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Esc</kbd>; ejecuta tareas nuevas y reinicia el Explorador de Windows. Ejecutar nueva tarea ofrece cinco opciones en «Ejecutar como».</td>
<td width="50%" valign="top"><b>Aspecto e idiomas</b><br>Fondo Mica, color de énfasis y tema claro u oscuro según Windows; 11 idiomas de interfaz</td>
</tr>
<tr>
<td width="50%" valign="top"><b>Actualizaciones integradas</b><br>Canales Estable y Beta, descarga en segundo plano y notas de la versión en la aplicación</td>
<td width="50%" valign="top"><b>Permisos y privacidad</b><br>Todos los procesos son visibles con una cuenta estándar; el servicio privilegiado y el inicio como administrador son opcionales. Sin telemetría de uso ni informes automáticos de errores (<a href="../PRIVACY.md#english">política de privacidad</a>, en inglés)</td>
</tr>
</table>

<details>
<summary><b>Añadir Argus a un cliente de IA</b></summary>

Active **Permitir clientes de IA** en el grupo **Acceso de IA** de la configuración y añada Argus de una de estas formas:

- **Mediante el cliente de IA**: haga clic en **Copiar instrucción** en la tarjeta **Configuración por el cliente de IA** y envíe la instrucción a un cliente de IA que pueda ejecutar comandos o editar archivos, como un asistente de programación; el cliente añadirá Argus a su propia configuración de MCP.
- **Manualmente**: haga clic en **Copiar configuración** en la tarjeta **Configuración del cliente** e incorpórela al archivo de configuración de MCP del cliente de IA. Es similar al ejemplo siguiente; la ruta del programa es la que muestra la tarjeta.

```json
{
  "mcpServers": {
    "argus": {
      "command": "C:\\Program Files\\Argus\\argus.exe",
      "args": ["--mcp"]
    }
  }
}
```

Los clientes de IA solo pueden leer datos: no pueden finalizar procesos ni cambiar la configuración, y no reciben líneas de comandos, títulos de ventana, nombres de cuenta, conexiones de red ni direcciones. Un cliente de IA puede enviar los resultados de las consultas al servicio de modelos que utiliza; revise su política de privacidad antes de activar esta opción. Más información en [Acceso de IA](../docs-en/guide/settings/ai-access.md), en inglés.

</details>

<sub>Debido a las limitaciones de espacio y de formato de imagen de un README, las demostraciones anteriores son recreaciones simplificadas de la interfaz de Argus con procesos y datos de ejemplo. Son solo orientativas; la aplicación real es la referencia. Explore la interfaz interactiva y el recorrido de funciones en el [sitio oficial](https://argustask.com/es/) desde el navegador, sin instalar la aplicación.</sub>

<a id="download"></a>

## 📦 Descarga

La última versión está disponible en [GitHub Releases](https://github.com/Ray-lea/Argus/releases/latest) o en la [página oficial de descargas](https://argustask.com/es/download/).

Las diferencias entre la versión instalada y la versión portátil, la verificación de las descargas y las actualizaciones se describen en [Instalación y actualizaciones](../docs-en/start/install.md), en inglés.

<a id="system-requirements"></a>

## 💻 Requisitos del sistema

- **Sistema operativo**: Windows 10 22H2 —compilación 19045— o posterior, incluido Windows 11; arquitecturas x64 y ARM64.
- **Gráficos**: dispositivo gráfico y controlador compatibles con DirectX 11.

Las versiones de Windows verificadas, las diferencias entre funciones y los permisos necesarios se detallan en la [guía de compatibilidad](../docs-en/guide/hardware-data.md#system-compatibility), en inglés.

<a id="keyboard-shortcuts"></a>

## 🔑 Atajos de teclado

| Acción | Teclas |
| --- | --- |
| Cambiar de página | <kbd>Ctrl</kbd>+<kbd>1</kbd> … <kbd>Ctrl</kbd>+<kbd>9</kbd> |
| Página siguiente / anterior | <kbd>Ctrl</kbd>+<kbd>Tab</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Tab</kbd> |
| Buscar procesos | <kbd>Ctrl</kbd>+<kbd>F</kbd> |
| Pausar temporalmente las actualizaciones | Mantener <kbd>Ctrl</kbd>; soltar para reanudar, en Procesos y Rendimiento |
| Abrir detalles | <kbd>Enter</kbd> |
| Finalizar tarea | <kbd>Alt</kbd>+<kbd>E</kbd> o <kbd>Delete</kbd>; <kbd>Shift</kbd>+<kbd>Delete</kbd> omite la confirmación |
| Mostrar u ocultar la ventana, global | <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Esc</kbd> |

La lista completa está en **Configuración → Atajos de teclado → Ver atajos**. La [guía de uso](../docs-en/guide/README.md), en inglés, incluye más detalles.

<a id="documentation"></a>

## 📚 Documentación

Las guías detalladas están en inglés. La [documentación en línea](https://argustask.com/en/docs/) ofrece ediciones estable y de desarrollo.

| Documento | Contenido |
| --- | --- |
| [Primeros pasos](../docs-en/start/quick-start.md) | Inicio rápido, presentación de Argus, instalación y actualizaciones, comparación con el Administrador de tareas de Windows |
| [Guía de uso](../docs-en/guide/README.md) | Interfaz y operaciones, bandeja y atajos, configuración, fuentes y límites de los datos de hardware |
| [Guía de desarrollo](../docs-en/development/README.md) | Entorno y comandos, compilación y cachés, referencias y medición del rendimiento |
| [Arquitectura](../docs-en/architecture/README.md) | Capas del sistema, flujo de datos, tecnologías y responsabilidades de los módulos |
| [Diseño](../docs-en/design/README.md) | Principios de diseño, animación de gráficos, aspecto y materiales de las ventanas |
| [Problemas conocidos](../docs-en/known-issues.md) | Limitaciones de la versión actual |
| [Registro de cambios](../changelog/es-ES.md) | Cambios detallados de cada versión |

<a id="community"></a>

## 💬 Comunidad

[![GitHub Discussions](https://img.shields.io/badge/GitHub-Discussions-181717?logo=github&logoColor=white)](https://github.com/Ray-lea/Argus/discussions) [![Grupo de QQ 453803497](https://img.shields.io/badge/QQ-453803497-12B7F5?logo=qq&logoColor=white)](https://qm.qq.com/q/97YqJAQRNK) [![Canal de Telegram @argustask](https://img.shields.io/badge/Telegram-%40argustask-26A5E4?logo=telegram&logoColor=white)](https://t.me/argustask)

Las preguntas de uso pueden plantearse en [GitHub Discussions](https://github.com/Ray-lea/Argus/discussions/categories/q-a). El grupo de QQ, de habla china, permite comunicar problemas, proponer funciones y conversar con otros usuarios. El canal de Telegram publica novedades de las versiones y del proyecto. Ambos se abren también desde **Acerca de → Unirse al grupo de QQ** y **Acerca de → Unirse al canal** en Argus.

<a id="build-from-source"></a>

## 🔧 Compilar desde el código fuente

Requisitos:

- Cadena de herramientas Rust `stable-x86_64-pc-windows-msvc` o `stable-aarch64-pc-windows-msvc`, versión 1.100.0 o posterior.
- Node.js 26.x desde 26.13.1, o 24.x LTS desde 24.22.3, y pnpm 12.26.0.
- Visual Studio Build Tools con la carga de trabajo de desarrollo de escritorio con C++.

Ejecutar en PowerShell desde la raíz del repositorio:

```powershell
.\start.bat           # Desarrollo: recompila y reinicia al cambiar Rust o recursos; si falla, conserva la instancia actual
.\start.bat build     # Compilación de distribución: genera target\release\argus.exe
```

La [guía de desarrollo](../docs-en/development/README.md), en inglés, explica las comprobaciones de código, la creación del instalador y la limpieza de cachés.

<a id="contributing"></a>

## 🤝 Contribuir

Se agradecen los informes de problemas y las solicitudes de cambios. Antes de contribuir, consulte la [guía de contribución](../.github/contributing/CONTRIBUTING.es.md). Las vulnerabilidades deben comunicarse de forma privada según la [política de seguridad](../.github/SECURITY.md), en chino.

<a id="roadmap"></a>

## 🧭 Hoja de ruta

Consulte el [registro de cambios](../changelog/es-ES.md) para conocer las novedades publicadas y la [hoja de ruta](../docs-en/roadmap.md) (en inglés) para conocer los planes. Estas son algunas de las tareas previstas.

- [ ] **Más sensores de hardware**: ampliar la cobertura de hardware de consumo mediante el controlador oficial PawnIO; consultar el [hardware compatible](../docs-en/guide/hardware-data.md), en inglés.
- [ ] **Más combinaciones de teclas**: distinguir modificadores izquierdos y derechos, y admitir combinaciones compuestas solo por modificadores o por dos teclas normales.

<a id="code-signing-policy"></a>

## 🔐 Política de firma de código

El servicio gratuito de firma de código lo proporciona [SignPath.io](https://about.signpath.io/) y el certificado lo proporciona [SignPath Foundation](https://signpath.org/).

Free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

La firma de prueba está integrada. Actualmente, las versiones oficiales se distribuyen sin firmas de Windows Authenticode. Cuando se active la firma de producción, abarcará la aplicación Argus, los auxiliares del Administrador de tareas, el desinstalador y el instalador compilados desde este repositorio mediante GitHub Actions. Los programas de terceros incluidos conservarán sus firmas originales.

- **Responsable del código y las revisiones**: [@Ray-lea](https://github.com/Ray-lea), encargado de mantener el código y revisar contribuciones externas.
- **Responsable de las aprobaciones**: [@Ray-lea](https://github.com/Ray-lea), encargado de aprobar manualmente cada solicitud de firma de producción.
- **Política de privacidad**: [English](../PRIVACY.md#english) · [简体中文](../PRIVACY.md#简体中文). Describe la búsqueda de actualizaciones activada de forma predeterminada, el uso alternativo de proxies, las descargas de PawnIO bajo demanda, los comentarios voluntarios y el tratamiento de datos por terceros.

Las actualizaciones integradas utilizan una clave de publicación Minisign independiente para verificar los instaladores y sus números de versión. Windows Authenticode identifica al firmante del ejecutable.

<a id="acknowledgements"></a>

## 🙏 Agradecimientos

Argus se basa en los siguientes proyectos de código abierto:

| Proyecto | Uso |
| --- | --- |
| [GPUI Kit](https://gpui-kit.com/) | Componentes nativos de escritorio, ventanas, tablas y gráficos |
| [windows-rs](https://github.com/microsoft/windows-rs) | Enlaces de Rust para las API nativas de Windows |
| [Biome](https://biomejs.dev/), [NSIS](https://nsis.sourceforge.io/) | Comprobaciones de desarrollo y empaquetado para Windows |
| [serde](https://serde.rs/), [reqwest](https://github.com/seanmonstar/reqwest) y otros crates de Rust | Serialización, solicitudes de red y funciones básicas |
| [PawnIO](https://pawnio.eu/), [PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) | Controlador firmado y módulos de recopilación para los sensores opcionales del kernel |
| [ZenStates-Core](https://github.com/irusanov/ZenStates-Core), [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor), [GNR-SMU](https://github.com/Kyworn/gnr-smu) | Referencias de la disposición de registros de CPU, como las tablas AMD SMU |
| [Intel IGCL](https://github.com/intel/drivers.gpu.control-library), [AMD ADL](https://github.com/GPUOpen-LibrariesAndSDKs/display-library) | Interfaces de telemetría de GPU |

La lista completa de componentes de terceros y sus avisos de licencia se encuentra en [THIRD-PARTY-NOTICES.txt](../THIRD-PARTY-NOTICES.txt).

Gracias a la comunidad [LINUX DO](https://linux.do/) por su apoyo.

<!-- supporters:start · node scripts/supporters.mjs -->
<p align="center">
  <a href="https://github.com/bronyaicu" target="_blank" rel="noopener"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/supporters/bronyaicu-es-dark.svg"><img src="../docs/images/supporters/bronyaicu-es-light.svg" width="720" alt="Apoyo al proyecto &amp; agradecimiento especial: bronyaicu"></picture></a>
</p>
<!-- supporters:end -->

<a id="star-history"></a>

## ⭐ Historial de estrellas y reconocimientos

Si Argus resulta útil en el trabajo diario, una estrella en GitHub es una forma directa de apoyar el proyecto y ayudar a que más personas lo descubran.

<a href="https://www.star-history.com/#Ray-lea/Argus&Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=Ray-lea/Argus&type=Date&theme=dark">
    <img src="https://api.star-history.com/svg?repos=Ray-lea/Argus&type=Date" alt="Evolución del número de estrellas de Argus">
  </picture>
</a>

Aplicación destacada en la [vitrina oficial de GPUI Kit](https://gpui-kit.com/apps/) e incluida en el [número 422 del Tech Enthusiast Weekly de Ruan Yifeng](https://www.ruanyifeng.com/blog/2026/12/weekly-issue-422.html) (en chino).

<a href="https://next.ossinsight.io/widgets/official/compose-recent-active-contributors?repo_id=1415551131&limit=30" target="_blank" style="display: block" align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://next.ossinsight.io/widgets/official/compose-recent-active-contributors/thumbnail.png?repo_id=1415551131&limit=30&image_size=auto&color_scheme=dark" width="655" height="auto">
    <img alt="Active Contributors of Ray-lea/Argus - Last 28 days" src="https://next.ossinsight.io/widgets/official/compose-recent-active-contributors/thumbnail.png?repo_id=1415551131&limit=30&image_size=auto&color_scheme=light" width="655" height="auto">
  </picture>
</a>

<!-- Made with [OSS Insight](https://ossinsight.io/) -->

<a id="license"></a>

## 📄 Licencia

Argus es software libre distribuido bajo la [Licencia Pública General Affero de GNU](../LICENSE), versión 3 o, a elección del usuario, cualquier versión posterior (`AGPL-3.0-or-later`).

<div align="center">
<br>
<sub>Argus · Administrador de tareas para Windows · © 2026 Argus contributors</sub>
</div>
