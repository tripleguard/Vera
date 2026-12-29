import silhouette from '../assets/vera-face.svg';

export function VeraWordmark() {
    return (
        <span className="vera-workspace-brand">
            <img src={silhouette} alt="" draggable={false} />
            <strong>Vera</strong>
        </span>
    );
}
