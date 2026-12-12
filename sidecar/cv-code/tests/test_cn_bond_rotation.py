"""Replay sanitized six-column selector samples through production matching.

The source fixture has bond 9/10 and is not a full-bond trigger. No ADB, quest,
shop or inventory mutation occurs here; rotation/cap transactions are Rust tests.
"""
from pathlib import Path
import cv2
import pytest
from mash_cv import cv

DATA=Path(__file__).parent/'test_data/cn_bond_rotation'

@pytest.mark.parametrize('width',[1280,1920,2560])
@pytest.mark.parametrize('name,x',[('mori',.66),('shakespeare',.22)])
def test_portrait_inside_live_bond_card(width,name,x,tmp_path):
    frame=cv2.resize(cv2.imread(str(DATA/'selector.png')),(width,width*9//16))
    file=tmp_path/'frame.png';cv2.imwrite(str(file),frame)
    match=cv._handle_find_region_command(dict(imagePath=str(file),templatePath=str(DATA/f'{name}.png'),
        region=dict(x=x,y=.615,w=.13,h=.25),templateSize=dict(w=round(width*.124),h=round(width*.124)),
        templateCrop=dict(x=.2,y=.28,w=.6,h=.34),threshold=.93))
    assert match['found'],match
    assert match['score']>=.93

@pytest.mark.parametrize('file',['wrong.png','shakespeare.png'])
def test_other_servant_is_not_selected_as_source(file):
    match=cv._handle_find_region_command(dict(imagePath=str(DATA/'selector.png'),templatePath=str(DATA/file),
        region=dict(x=.66,y=.615,w=.13,h=.25),templateSize=dict(w=238,h=238),
        templateCrop=dict(x=.2,y=.28,w=.6,h=.34),threshold=.93))
    assert not match['found']
