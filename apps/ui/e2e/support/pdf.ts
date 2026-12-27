/** Считаем объекты страниц PDF, исключая дерево /Pages и метки /PageLabel. */
export const pdfPageCount = (pdf: Buffer) =>
	pdf.toString('latin1').match(/\/Type\s*\/Page(?![A-Za-z])/g)?.length ?? 0;
