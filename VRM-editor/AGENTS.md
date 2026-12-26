# Анимации FBX

Для задач по анимации сначала прочитай [MOTION_CONTEXT.md](MOTION_CONTEXT.md). Там указаны текущая модель, примеры клипов, пути в модах и проверки перед выдачей FBX.

Для создания анимаций под inka.vrm в этом проекте уже есть tools/motion-kit/README.md и локальный Node.js-экспортёр. Из tools/motion-kit команда node motion.mjs build nod output.fbx проверяет весь путь от ключевых поз до повторного чтения FBX. Для простых жестов есть clips/nod.json, для движений всего тела с юбкой — clips/boredom.cjs. Профиль учитывает Mixamo, оси VRM 0 и AIMate.BakedSkirt. Для нового видео есть node motion.mjs sheet input.mp4 sheet.jpg. Цветовой трекер Boredom специфичен для исходного видео.
