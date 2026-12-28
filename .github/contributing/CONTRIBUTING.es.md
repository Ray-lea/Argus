# Cómo contribuir

[简体中文](../CONTRIBUTING.md) · [繁體中文](CONTRIBUTING.zh-TW.md) · [English](CONTRIBUTING.en.md) · **Español** · [Deutsch](CONTRIBUTING.de.md) · [日本語](CONTRIBUTING.ja.md) · [한국어](CONTRIBUTING.ko.md) · [Français](CONTRIBUTING.fr.md) · [Русский](CONTRIBUTING.ru.md) · [Türkçe](CONTRIBUTING.tr.md) · [Português (Brasil)](CONTRIBUTING.pt-BR.md)

Gracias por el interés en Argus. Lea esta guía antes de abrir un issue o una solicitud de cambios (PR).

## Informar de problemas

- Las plantillas de issue cubren informes de errores, lecturas anómalas, compatibilidad de hardware, sugerencias de funciones y problemas de traducción; para dudas de uso, utilice [Discussions](https://github.com/Ray-lea/Argus/discussions/categories/q-a). Cada issue debe tratar un solo problema o solicitud.
- Antes de sugerir una función, consulte las [solicitudes no previstas](../../docs/not-planned.md) (en chino).
- Los informes de errores y lecturas anómalas requieren información de diagnóstico: en **Acerca de**, haga clic en **Copiar información de diagnóstico** y pegue el contenido (versión, estado de ejecución, hardware y configuración de pantalla). Si Argus no puede iniciarse, indique la versión completa de Argus, la versión de Windows y el método de instalación.
- Los informes de errores y lecturas anómalas deben adjuntar registros de diagnóstico; los issues sin registros se cerrarán directamente. Los registros se encuentran en **Acerca de → Abrir carpeta de registro**; si Argus no inicia, introduzca `%LOCALAPPDATA%\dev.argus.taskmanager\logs\diagnostics` en la barra de direcciones del Explorador de archivos. Adjunte los registros correspondientes al momento del problema e indique la hora y la zona horaria. En caso de bloqueo del sistema o pantalla azul, utilice registros existentes y no vuelva a provocar el fallo solo para rellenar el formulario.
- Cuando Argus indique que un hardware aún no es compatible, utilice la plantilla de compatibilidad de hardware: en **Acerca de → Compatibilidad de hardware**, haga clic en **Ver**, luego en **Copiar informe** y pegue el resultado. No es necesario adjuntar registros. El contenido del informe y los pasos siguientes se explican en [compatibilidad de hardware](../../docs/guide/hardware-support.md) (en chino). Antes de escribir código de compatibilidad, lea [cómo añadir hardware](../../docs/development/hardware-support.md) (en chino).
- No publique vulnerabilidades de seguridad de forma abierta; comuníquelas en privado según la [política de seguridad](../SECURITY.md) (en chino).

## Contribuir con traducciones

Argus ha alcanzado el límite de 15 idiomas integrados en la interfaz. Para añadir otro idioma, cree un archivo `.argusplugin` y compártalo en la categoría [Language Plugins](https://github.com/Ray-lea/Argus/discussions/categories/language-plugins). La [guía fijada en inglés y chino](https://github.com/Ray-lea/Argus/discussions/913) explica cómo publicar y actualizar un complemento.

Para mejorar una traducción existente, utilice la plantilla **Translation issue** o envíe una solicitud de cambios en `locales/`.

## Solicitudes de cambios (PR)

- Para cambios grandes (nuevas funciones, cambios de arquitectura, nuevas dependencias), consulte primero las [solicitudes no previstas](../../docs/not-planned.md) (en chino) y después abra un issue para debatir el enfoque.
- Cada PR debe centrarse en una sola tarea.
- Para funciones que requieran privilegios de administrador o un controlador de kernel, explique primero en un issue la necesidad y los límites de seguridad.

> [!IMPORTANT]
> Los PR que afecten a la interfaz de usuario deben verificarse a fondo e incluir capturas de pantalla y grabaciones de vídeo, especialmente en rediseños amplios. Todo diseño de interfaz debe cumplir los estándares modernos de UI y mantener coherencia con el diseño actual de la aplicación; consulte los [principios de diseño](../../docs/design/README.md) (en chino). No se aceptan contribuciones de diseño frontend de baja calidad y los PR que no cumplan estos requisitos se cerrarán directamente.

### Descripción del PR

- Complete la [plantilla de PR](../pull_request_template.md) con el resumen de cambios, motivo, enfoque, detalles, impacto y verificación; complete referencias, nuevas funciones y resumen de optimizaciones según corresponda. El texto puede escribirse en chino o en inglés; mantenga breves los cambios sencillos.
- Para nuevas funciones, describa el punto de entrada, los pasos de uso, el estado predeterminado, el alcance y los resultados, incluidos los casos sin datos, acciones no disponibles o cuando ya se ha alcanzado el estado objetivo. Si se modifican ajustes, formatos de historial, IPC o permisos, explique la compatibilidad y el impacto en la actualización. Si depende de otros PR, indique el orden de fusión y proporcione un enlace de comparación para el cambio independiente.
- Los cambios de UI deben incluir capturas de pantalla de la aplicación en ejecución tras el cambio (disposición, estilo, texto, interacción y correcciones visuales). Para ajustes de una interfaz existente se recomienda incluir una comparativa antes/después; los cambios de interacción, animación, desplazamiento o rediseños amplios deben incluir también una grabación o secuencia de fotogramas. Suba o incruste las imágenes en el cuerpo del PR e indique el estado de la página, idioma, tema, tamaño de ventana y escala; especifique si se usan datos simulados. Capture solo la ventana o región relevante; consulte [capturas y grabación](../../docs/development/gpui/verification.md#截图与录制) (en chino).
- El registro de verificación debe incluir el commit o la versión compilada, el entorno, el origen de datos, los pasos o comandos, los resultados esperados y reales, así como los escenarios no cubiertos y su motivo. Si existen fallos previos en `main`, adjunte el commit base y el resultado comparativo con el mismo entorno y comando. Si cambios posteriores alteran el comportamiento, actualice la descripción, capturas y verificación.

### Entorno de desarrollo

Consulte los requisitos, comandos habituales y métodos de verificación en la [guía de desarrollo](../../docs/development/README.md) (en chino) y la estructura del código en [arquitectura](../../docs/architecture/README.md) (en chino).

### Comprobaciones previas al envío

- Realice la verificación local según el alcance del cambio: redacte la documentación siguiendo la [guía de estilo de documentación](../../docs/development/docs-style.md) (en chino), ejecute `pnpm docs:lint` y revise diferencias y hechos; verifique comentarios; compruebe el formato de traducciones y ejecute `pnpm i18n`; ejecute las pruebas y comprobaciones de compilación pertinentes para cambios en Rust y scripts; verifique la interfaz y la interacción reales para cambios de UI.
- Antes de un lanzamiento oficial, o ante cambios amplios (interfaces públicas, formatos de datos, dependencias, cadena de compilación) difíciles de cubrir localmente, ejecute el conjunto completo `start.bat check`: Biome, revisión de documentación, traducciones, código generado, pruebas de scripts, rustfmt, Clippy (`-D warnings`) y pruebas de Rust. GitHub Actions en los PR sigue ejecutando la verificación completa, además de revisar los mensajes de commit, vulnerabilidades en dependencias y avisos de licencias de terceros.
- Para cambios que afecten al coste continuo (muestreo, renderizado, animaciones, caché o planificación), aporte datos comparativos y condiciones de medición según la [guía de rendimiento y medición](../../docs/development/performance.md) (en chino); para cambios estáticos de diseño o texto, compruebe las pantallas afectadas. Los tirones y regresiones de rendimiento se tratan como errores.
- Cuando cambie el comportamiento (atajos, ajustes, valores predeterminados, responsabilidades de módulos), actualice la documentación correspondiente y las demostraciones afectadas del sitio web. Tras modificar dependencias, ejecute `node scripts/notices.mjs` y confirme el archivo `THIRD-PARTY-NOTICES.txt` actualizado.

### Mensajes de commit

Tanto los mensajes de commit como los títulos de PR deben seguir [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/) con el formato `<type>(<scope>): <descripción>`. Se comprueban automáticamente en los PR; en local puede ejecutar:

```bash
pnpm commitlint origin/main..HEAD
```

Consulte los tipos, ámbitos y ejemplos válidos en [commits y lanzamientos](../../docs/development/release.md#提交信息) (en chino).

### Convenciones de código

- Los textos de la interfaz usan chino escrito formal; al añadir o modificar textos, sincronice todos los idiomas compatibles y siga la [guía de internacionalización y glosario](../../docs/development/i18n.md) (en chino). Los comentarios de código deben estar en inglés.
- La capa de recopilación utiliza únicamente APIs nativas de NT y Win32 sin introducir WMI, y debe funcionar con privilegios de usuario estándar.
- Los archivos de texto usan saltos de línea LF; los archivos `.bat` usan CRLF.

## Contribuciones asistidas por IA

Los issues y solicitudes de cambios elaborados con asistencia de IA deben indicarlo en el cuerpo y especificar el modelo exacto y la versión utilizados. Tanto para redactar el texto como para escribir código o documentación, indique el nombre concreto del modelo y su versión; no escriba únicamente «AI» ni el nombre de una herramienta.

Los issues generados únicamente por IA sin contexto, revisión humana ni una descripción clara de la situación concreta se cerrarán directamente.

## Licencia

Las contribuciones enviadas a este repositorio se publican bajo la misma licencia que el proyecto: [GNU Affero General Public License v3.0 o posterior](../../LICENSE) (`AGPL-3.0-or-later`).
