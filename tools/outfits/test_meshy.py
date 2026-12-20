import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import meshy


class SubmissionTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.root = Path(self.directory.name)
        (self.root / 'input.png').write_bytes(b'input')
        self.root_patch = patch.object(meshy, 'ROOT', self.root)
        self.root_patch.start()
        self.addCleanup(self.root_patch.stop)
        self.path = self.root / 'record.json'
        self.config = dict(parameters={'ai_model': 'meshy-7.1'}, parts=[
            dict(id='top', target_triangles=2200, views=[{'path': 'input.png'}])])
        self.record = {'tasks': []}

    def test_resume_does_not_submit_twice(self):
        with patch.object(meshy, 'request', return_value={'result': 'task-1'}) as request:
            meshy.submit(self.config, self.record, self.path)
            restored = json.loads(self.path.read_text())
            meshy.submit(self.config, restored, self.path)
            self.assertEqual(request.call_count, 1)

    def test_timeout_leaves_reconciliation_marker(self):
        with patch.object(meshy, 'request', side_effect=TimeoutError):
            with self.assertRaises(TimeoutError):
                meshy.submit(self.config, self.record, self.path)
        restored = json.loads(self.path.read_text())
        with patch.object(meshy, 'request') as request:
            with self.assertRaisesRegex(ValueError, 'Uncertain submission'):
                meshy.submit(self.config, restored, self.path)
            request.assert_not_called()

    def test_changed_input_requires_new_record(self):
        with patch.object(meshy, 'request', return_value={'result': 'task-1'}):
            meshy.submit(self.config, self.record, self.path)
        (self.root / 'input.png').write_bytes(b'changed')
        with patch.object(meshy, 'request') as request:
            with self.assertRaisesRegex(ValueError, 'Inputs/settings changed'):
                meshy.submit(self.config, self.record, self.path)
            request.assert_not_called()

    def test_missing_later_input_prevents_all_paid_requests(self):
        self.config['parts'].append(dict(id='pants', target_triangles=1300,
                                          views=[{'path': 'missing.png'}]))
        with patch.object(meshy, 'request') as request:
            with self.assertRaises(FileNotFoundError):
                meshy.submit(self.config, self.record, self.path)
            request.assert_not_called()

    def test_multi_image_payload_is_unchanged(self):
        with patch.object(meshy, 'request', return_value={'result': 'task-1'}) as request:
            meshy.submit(self.config, self.record, self.path)
        url, payload = request.call_args.args
        self.assertEqual(url, meshy.API + 'multi-image-to-3d')
        self.assertEqual(len(payload['image_urls']), 1)
        self.assertNotIn('image_url', payload)

    def test_image_to_3d_sends_one_image(self):
        self.config.update(endpoint='image-to-3d', parameters={
            'model_type': 'smart-topology', 'ai_model': 'meshy-t2.5'})
        with patch.object(meshy, 'request', return_value={'result': 'task-1'}) as request:
            meshy.submit(self.config, self.record, self.path)
        url, payload = request.call_args.args
        self.assertEqual(url, meshy.API + 'image-to-3d')
        self.assertTrue(payload['image_url'].startswith('data:image/png;base64,'))
        self.assertNotIn('image_urls', payload)
        self.assertEqual(payload['target_polycount'], 2200)

    def test_image_to_3d_rejects_multiple_views_before_paid_requests(self):
        self.config['endpoint'] = 'image-to-3d'
        (self.root / 'back.png').write_bytes(b'back')
        self.config['parts'][0]['views'].append({'path': 'back.png'})
        with patch.object(meshy, 'request') as request:
            with self.assertRaisesRegex(ValueError, 'takes one view'):
                meshy.submit(self.config, self.record, self.path)
            request.assert_not_called()

    def test_unknown_endpoint_is_rejected(self):
        self.config['endpoint'] = 'text-to-3d'
        with patch.object(meshy, 'request') as request:
            with self.assertRaisesRegex(ValueError, 'Unknown endpoint'):
                meshy.submit(self.config, self.record, self.path)
            request.assert_not_called()


class CollectTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.root = Path(self.directory.name)
        self.root_patch = patch.object(meshy, 'ROOT', self.root)
        self.root_patch.start()
        self.addCleanup(self.root_patch.stop)
        self.path = self.root / 'record.json'
        self.config = {'output_dir': 'out'}
        self.record = {'endpoint': meshy.API + 'image-to-3d',
                       'tasks': [{'part_id': 'top', 'task_id': 'task-1'}]}

    def fake_download(self, url, path):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(url.encode())

    def test_saves_low_poly_model_and_polycount(self):
        result = {
            'status': 'SUCCEEDED', 'progress': 100, 'target_polycount': 2200,
            'model_urls': {'glb': 'main-glb'},
            'low_poly': {'id': 'low-1', 'status': 'SUCCEEDED', 'task_error': None,
                         'model_urls': {'glb': 'low-glb', 'fbx': 'low-fbx'},
                         'thumbnail_url': 'low-preview'},
        }
        with patch.object(meshy, 'request', return_value=result) as request, \
                patch.object(meshy, 'download', side_effect=self.fake_download):
            meshy.collect(self.config, self.record, self.path)
        request.assert_called_once_with(meshy.API + 'image-to-3d/task-1')
        task = json.loads(self.path.read_text())['tasks'][0]
        self.assertEqual(task['target_polycount'], 2200)
        self.assertEqual(task['low_poly'], {'id': 'low-1', 'status': 'SUCCEEDED', 'task_error': None})
        self.assertEqual([f['path'] for f in task['files']],
                         ['out/top/source.glb', 'out/top/low-poly.glb', 'out/top/low-poly.fbx'])

    def test_failed_low_poly_keeps_main_model(self):
        result = {
            'status': 'SUCCEEDED', 'model_urls': {'glb': 'main-glb'},
            'low_poly': {'id': None, 'status': 'FAILED', 'model_urls': None,
                         'task_error': {'message': 'failed'}},
        }
        with patch.object(meshy, 'request', return_value=result), \
                patch.object(meshy, 'download', side_effect=self.fake_download):
            meshy.collect(self.config, self.record, self.path)
        task = json.loads(self.path.read_text())['tasks'][0]
        self.assertEqual(task['low_poly']['status'], 'FAILED')
        self.assertEqual([f['path'] for f in task['files']], ['out/top/source.glb'])

    def test_existing_multi_image_record_polls_same_url(self):
        self.record['endpoint'] = 'https://api.meshy.ai/openapi/v1/multi-image-to-3d'
        with patch.object(meshy, 'request', return_value={'status': 'IN_PROGRESS'}) as request:
            meshy.collect(self.config, self.record, self.path)
        request.assert_called_once_with('https://api.meshy.ai/openapi/v1/multi-image-to-3d/task-1')


if __name__ == '__main__':
    unittest.main()
