import type { ChecklistDevice } from '$api/ChecklistDevice';
import type { ChecklistTemplateUsage } from '$api/ChecklistTemplateUsage';
import type { ChecklistTemplates } from '$api/ChecklistTemplates';
import { request } from './client.js';

export const loadTemplates = () => request<ChecklistTemplates>('GET', '/checklist-templates');
export const loadTemplateUsage = ({ device_type, brand, model }: ChecklistDevice) =>
	request<ChecklistTemplateUsage[]>('GET', '/checklist-templates/usage', {
		query: { device_type, brand, model }
	});
export const saveTemplates = (body: ChecklistTemplates) =>
	request<ChecklistTemplates>('PUT', '/checklist-templates', { body });
